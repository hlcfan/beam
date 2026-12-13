//! Where Beam keeps its data root.
//!
//! The data root can move to a folder the user picks in Settings. The choice is
//! recorded in `data-location.toml` in the OS config folder and applies on the
//! next launch. The local root and the logs folder never move.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::error::{BeamError, Result};
use crate::models::DataLocationFile;
use crate::paths::{self, DataRootPaths};
use crate::schema::{SchemaKind, validate_schema_version};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DataRootSource {
    /// A `data` folder next to the app. Settings cannot change it.
    Portable,
    /// A folder chosen in Settings.
    Custom,
    /// `$HOME/beam`.
    #[default]
    Default,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedDataRoot {
    pub paths: DataRootPaths,
    pub source: DataRootSource,
    /// The data root used when no custom folder is set.
    pub default_root: PathBuf,
    /// Where the chosen folder is recorded. `None` when the OS has no config folder.
    pub location_file: Option<PathBuf>,
    /// Why a chosen folder could not be used, for the startup warnings.
    pub warning: Option<String>,
}

static ACTIVE: OnceLock<ResolvedDataRoot> = OnceLock::new();

/// The data root this process uses. It is resolved once, so a change made in
/// Settings applies only after a restart.
pub fn active() -> &'static ResolvedDataRoot {
    ACTIVE.get_or_init(|| {
        resolve(&Inputs {
            install_dir: paths::install_dir(),
            home_dir: dirs::home_dir(),
            location_file: paths::data_location_file(),
            logs_root: paths::default_logs_root(),
        })
    })
}

/// Reads the recorded data root. Returns `None` when no folder was chosen.
pub fn read_location_file(path: &Path) -> Result<Option<DataLocationFile>> {
    let content = match fs::read_to_string(path) {
        Ok(content) => content,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(BeamError::Io {
                path: path.to_path_buf(),
                source,
            });
        }
    };
    let file: DataLocationFile =
        toml::from_str(&content).map_err(|source| BeamError::TomlDecode {
            path: path.to_path_buf(),
            source,
        })?;
    validate_schema_version(SchemaKind::DataLocation, file.schema_version)?;
    Ok(Some(file))
}

/// Records `data_root` as the data root for the next launch.
pub fn write_location_file(path: &Path, data_root: &Path) -> Result<()> {
    let parent = path.parent().ok_or_else(|| BeamError::Validation {
        message: format!("Invalid data location file path: {}", path.display()),
    })?;
    fs::create_dir_all(parent).map_err(|source| BeamError::Io {
        path: parent.to_path_buf(),
        source,
    })?;
    let encoded = toml::to_string_pretty(&DataLocationFile::new(data_root.to_path_buf()))?;
    let temporary = path.with_extension("toml.tmp");
    fs::write(&temporary, encoded).map_err(|source| BeamError::Io {
        path: temporary.clone(),
        source,
    })?;
    fs::rename(&temporary, path).map_err(|source| {
        let _ = fs::remove_file(&temporary);
        BeamError::Io {
            path: path.to_path_buf(),
            source,
        }
    })
}

/// Removes the recorded data root, so the next launch uses the default.
pub fn clear_location_file(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(source) => Err(BeamError::Io {
            path: path.to_path_buf(),
            source,
        }),
    }
}

/// What a picked folder holds, relative to the current data root.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetKind {
    /// The current data root.
    Current,
    /// A folder with a `workspaces.toml`.
    ExistingData,
    /// An empty folder, or one that does not exist yet.
    Empty,
}

/// How to switch to a new data root.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataRootChange {
    /// Copy the current data into an empty folder, then use it.
    Move,
    /// Use an empty folder; Beam creates a default workspace there.
    StartEmpty,
    /// Use a folder that already holds Beam data.
    UseExisting,
}

/// Checks a picked folder against the current data root. Errors are user-facing.
pub fn classify_target(
    current_root: &Path,
    picked: &Path,
) -> std::result::Result<TargetKind, String> {
    if !picked.is_absolute() {
        return Err("Choose an absolute folder path.".into());
    }
    let current = canonical_path(current_root)?;
    let target = canonical_path(picked)?;
    if target == current {
        return Ok(TargetKind::Current);
    }
    if target.starts_with(&current) || current.starts_with(&target) {
        return Err("Choose a folder outside the current data folder.".into());
    }
    if target.exists() && !target.is_dir() {
        return Err("Choose a folder, not a file.".into());
    }
    if target.join(paths::WORKSPACES_REGISTRY_FILE_NAME).is_file() {
        check_writable(&target)?;
        return Ok(TargetKind::ExistingData);
    }
    if !is_empty_folder(&target)? {
        return Err("Choose an empty folder or one that holds Beam data.".into());
    }
    if target.exists() {
        check_writable(&target)?;
    }
    Ok(TargetKind::Empty)
}

/// Switches the recorded data root to `target`. `Move` copies the current data
/// first and leaves the old folder in place. The location file is written only
/// after the copy succeeds, so a failure leaves the current folder in use.
pub fn apply_change(
    active: &ResolvedDataRoot,
    target: &Path,
    change: DataRootChange,
) -> std::result::Result<(), String> {
    if active.source == DataRootSource::Portable {
        return Err("Beam is running in portable mode.".into());
    }
    let location_file = active
        .location_file
        .as_deref()
        .ok_or("Beam cannot find the system config folder.")?;
    let kind = classify_target(&active.paths.root, target)?;
    let target = canonical_path(target)?;
    match (change, kind) {
        (DataRootChange::Move, TargetKind::Empty) => copy_data_root(&active.paths.root, &target)?,
        (DataRootChange::StartEmpty, TargetKind::Empty) => {
            fs::create_dir_all(&target)
                .map_err(|error| format!("Could not create {}: {error}", target.display()))?;
        }
        (DataRootChange::UseExisting, TargetKind::ExistingData) => {}
        (_, TargetKind::Current) => return Ok(()),
        _ => return Err("The folder changed since you picked it. Pick it again.".into()),
    }
    let record = if target == canonical_path(&active.default_root)? {
        clear_location_file(location_file)
    } else {
        write_location_file(location_file, &target)
    };
    record.map_err(|error| format!("Could not save the data folder location: {error}"))
}

/// Resolves symlinks, including for a path whose last parts do not exist yet.
fn canonical_path(path: &Path) -> std::result::Result<PathBuf, String> {
    let mut existing = path;
    let mut missing = Vec::new();
    loop {
        match fs::canonicalize(existing) {
            Ok(mut resolved) => {
                for name in missing.iter().rev() {
                    resolved.push(name);
                }
                return Ok(resolved);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let name = existing
                    .file_name()
                    .ok_or_else(|| format!("Invalid folder path: {}", path.display()))?;
                missing.push(name.to_os_string());
                existing = existing
                    .parent()
                    .ok_or_else(|| format!("Invalid folder path: {}", path.display()))?;
            }
            Err(error) => return Err(format!("Cannot open {}: {error}", path.display())),
        }
    }
}

/// A missing folder counts as empty. Finder's `.DS_Store` is ignored.
fn is_empty_folder(path: &Path) -> std::result::Result<bool, String> {
    let entries = match fs::read_dir(path) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(true),
        Err(error) => return Err(format!("Cannot open {}: {error}", path.display())),
    };
    for entry in entries {
        let entry = entry.map_err(|error| format!("Cannot open {}: {error}", path.display()))?;
        if entry.file_name() != ".DS_Store" {
            return Ok(false);
        }
    }
    Ok(true)
}

fn check_writable(path: &Path) -> std::result::Result<(), String> {
    let probe = path.join(format!(".beam-write-check-{}", ulid::Ulid::new()));
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
        .map_err(|_| "Beam cannot write to this folder.".to_string())?;
    let _ = fs::remove_file(&probe);
    Ok(())
}

/// Copies every file and folder under `from` into `to`, then checks that each
/// copied file has the same size. Symlinks are skipped. `workspaces.toml` is
/// copied last, so `to` is never taken for Beam data before the copy is whole.
/// On failure, everything copied is removed again: `to` held nothing but
/// `.DS_Store` before.
fn copy_data_root(from: &Path, to: &Path) -> std::result::Result<(), String> {
    let mut files = list_files(from)?;
    let registry = Path::new(paths::WORKSPACES_REGISTRY_FILE_NAME);
    files.sort_by_key(|(relative, _)| relative == registry);
    fs::create_dir_all(to)
        .map_err(|error| format!("Could not create {}: {error}", to.display()))?;
    copy_and_check(from, to, &files).inspect_err(|_| remove_copied(to))
}

fn copy_and_check(
    from: &Path,
    to: &Path,
    files: &[(PathBuf, u64)],
) -> std::result::Result<(), String> {
    for (relative, size) in files {
        let destination = to.join(relative);
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("Could not create {}: {error}", parent.display()))?;
        }
        let copied = fs::copy(from.join(relative), &destination)
            .map_err(|error| format!("Could not copy {}: {error}", relative.display()))?;
        if copied != *size {
            return Err(format!("Copy check failed for {}.", relative.display()));
        }
    }
    Ok(())
}

/// Best-effort removal of everything under `to` except `.DS_Store`.
fn remove_copied(to: &Path) {
    let Ok(entries) = fs::read_dir(to) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_name() == ".DS_Store" {
            continue;
        }
        let path = entry.path();
        let removed = match entry.file_type() {
            Ok(file_type) if file_type.is_dir() => fs::remove_dir_all(&path),
            _ => fs::remove_file(&path),
        };
        if let Err(error) = removed {
            log::warn!(
                "could not remove {} after a failed copy: {error}",
                path.display()
            );
        }
    }
}

/// Regular files under `root`, relative to it, with their sizes.
fn list_files(root: &Path) -> std::result::Result<Vec<(PathBuf, u64)>, String> {
    let mut files = Vec::new();
    let mut pending = vec![PathBuf::new()];
    while let Some(relative) = pending.pop() {
        let folder = root.join(&relative);
        let entries = fs::read_dir(&folder)
            .map_err(|error| format!("Cannot open {}: {error}", folder.display()))?;
        for entry in entries {
            let entry =
                entry.map_err(|error| format!("Cannot open {}: {error}", folder.display()))?;
            let file_type = entry
                .file_type()
                .map_err(|error| format!("Cannot open {}: {error}", entry.path().display()))?;
            let child = relative.join(entry.file_name());
            if file_type.is_dir() {
                pending.push(child);
            } else if file_type.is_file() {
                let size = entry
                    .metadata()
                    .map_err(|error| format!("Cannot open {}: {error}", entry.path().display()))?
                    .len();
                files.push((child, size));
            }
        }
    }
    Ok(files)
}

struct Inputs {
    install_dir: Option<PathBuf>,
    home_dir: Option<PathBuf>,
    location_file: Option<PathBuf>,
    logs_root: PathBuf,
}

/// Portable storage wins, then the recorded folder, then `$HOME/beam`.
/// A recorded folder that is missing or unreadable falls back to the default
/// with a warning. The location file is kept so the folder is used again once
/// it comes back.
fn resolve(inputs: &Inputs) -> ResolvedDataRoot {
    let defaults =
        DataRootPaths::home_defaults(inputs.home_dir.as_deref(), inputs.logs_root.clone());
    let default_root = defaults.root.clone();
    let resolved = |paths, source, warning| ResolvedDataRoot {
        paths,
        source,
        default_root: default_root.clone(),
        location_file: inputs.location_file.clone(),
        warning,
    };

    if let Some(portable) = inputs
        .install_dir
        .as_deref()
        .and_then(paths::portable_paths)
    {
        return resolved(portable, DataRootSource::Portable, None);
    }
    let Some(location_file) = inputs.location_file.as_deref() else {
        return resolved(defaults, DataRootSource::Default, None);
    };
    match read_location_file(location_file) {
        Ok(None) => resolved(defaults, DataRootSource::Default, None),
        Ok(Some(file)) if file.data_root.is_absolute() && file.data_root.is_dir() => {
            let paths = DataRootPaths::new(
                file.data_root,
                defaults.local_root.clone(),
                defaults.logs_root.clone(),
            );
            resolved(paths, DataRootSource::Custom, None)
        }
        Ok(Some(file)) => {
            let warning = format!(
                "Data folder {} was not found. Using {}.",
                file.data_root.display(),
                defaults.root.display()
            );
            resolved(defaults, DataRootSource::Default, Some(warning))
        }
        Err(error) => {
            let warning = format!(
                "Could not read {}: {error}. Using {}.",
                location_file.display(),
                defaults.root.display()
            );
            resolved(defaults, DataRootSource::Default, Some(warning))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use tempfile::tempdir;

    use super::{
        DataRootChange, DataRootSource, Inputs, ResolvedDataRoot, TargetKind, apply_change,
        classify_target, clear_location_file, read_location_file, resolve, write_location_file,
    };
    use crate::paths::DataRootPaths;

    fn inputs(base: &Path) -> Inputs {
        Inputs {
            install_dir: Some(base.join("app")),
            home_dir: Some(base.join("home")),
            location_file: Some(base.join("config").join("data-location.toml")),
            logs_root: base.join("logs"),
        }
    }

    #[test]
    fn uses_home_defaults_without_a_location_file() {
        let dir = tempdir().expect("tempdir");
        let resolved = resolve(&inputs(dir.path()));
        assert_eq!(resolved.source, DataRootSource::Default);
        assert_eq!(resolved.paths.root, dir.path().join("home").join("beam"));
        assert_eq!(
            resolved.paths.local_root,
            dir.path().join("home").join("beam_local")
        );
        assert_eq!(resolved.default_root, resolved.paths.root);
        assert_eq!(resolved.warning, None);
    }

    #[test]
    fn uses_the_recorded_folder_and_keeps_the_local_root() {
        let dir = tempdir().expect("tempdir");
        let inputs = inputs(dir.path());
        let custom = dir.path().join("synced").join("beam");
        std::fs::create_dir_all(&custom).expect("create custom root");
        write_location_file(inputs.location_file.as_deref().unwrap(), &custom)
            .expect("write location");

        let resolved = resolve(&inputs);
        assert_eq!(resolved.source, DataRootSource::Custom);
        assert_eq!(resolved.paths.root, custom);
        assert_eq!(resolved.paths.registry_file, custom.join("workspaces.toml"));
        assert_eq!(
            resolved.paths.local_root,
            dir.path().join("home").join("beam_local")
        );
        assert_eq!(resolved.paths.logs_root, dir.path().join("logs"));
        assert_eq!(resolved.default_root, dir.path().join("home").join("beam"));
    }

    #[test]
    fn portable_storage_ignores_the_location_file() {
        let dir = tempdir().expect("tempdir");
        let inputs = inputs(dir.path());
        std::fs::create_dir_all(dir.path().join("app").join("data")).expect("create data");
        let custom = dir.path().join("custom");
        std::fs::create_dir_all(&custom).expect("create custom root");
        write_location_file(inputs.location_file.as_deref().unwrap(), &custom)
            .expect("write location");

        let resolved = resolve(&inputs);
        assert_eq!(resolved.source, DataRootSource::Portable);
        assert_eq!(
            resolved.paths.root,
            dir.path().join("app").join("data").join("beam")
        );
    }

    #[test]
    fn missing_recorded_folder_falls_back_with_a_warning() {
        let dir = tempdir().expect("tempdir");
        let inputs = inputs(dir.path());
        let location_file = inputs.location_file.clone().unwrap();
        let missing = dir.path().join("unplugged").join("beam");
        write_location_file(&location_file, &missing).expect("write location");

        let resolved = resolve(&inputs);
        assert_eq!(resolved.source, DataRootSource::Default);
        assert_eq!(resolved.paths.root, dir.path().join("home").join("beam"));
        let warning = resolved.warning.expect("warning");
        assert!(warning.contains(&missing.display().to_string()));
        assert!(location_file.exists(), "the choice is kept for next launch");
    }

    #[test]
    fn unreadable_location_file_falls_back_with_a_warning() {
        let dir = tempdir().expect("tempdir");
        let inputs = inputs(dir.path());
        let location_file = inputs.location_file.clone().unwrap();
        std::fs::create_dir_all(location_file.parent().unwrap()).expect("create config");
        std::fs::write(&location_file, "not = [valid").expect("write junk");

        let resolved = resolve(&inputs);
        assert_eq!(resolved.source, DataRootSource::Default);
        assert!(resolved.warning.is_some());
    }

    #[test]
    fn relative_recorded_folder_is_ignored() {
        let dir = tempdir().expect("tempdir");
        let inputs = inputs(dir.path());
        write_location_file(
            inputs.location_file.as_deref().unwrap(),
            &PathBuf::from("relative/beam"),
        )
        .expect("write location");

        let resolved = resolve(&inputs);
        assert_eq!(resolved.source, DataRootSource::Default);
        assert!(resolved.warning.is_some());
    }

    #[test]
    fn location_file_round_trips_and_clears() {
        let dir = tempdir().expect("tempdir");
        let file = dir.path().join("config").join("data-location.toml");
        assert_eq!(read_location_file(&file).expect("read missing"), None);

        write_location_file(&file, Path::new("/data/beam")).expect("write");
        let read = read_location_file(&file).expect("read").expect("present");
        assert_eq!(read.data_root, PathBuf::from("/data/beam"));
        assert_eq!(read.schema_version, crate::schema::SCHEMA_VERSION_V1);

        clear_location_file(&file).expect("clear");
        assert!(!file.exists());
        clear_location_file(&file).expect("clearing twice is fine");
    }

    #[test]
    fn location_file_rejects_other_schema_versions() {
        let dir = tempdir().expect("tempdir");
        let file = dir.path().join("data-location.toml");
        std::fs::write(
            &file,
            "schema_version = 9\ndata_root = \"/x\"\nupdated_at = \"2026-12-13T00:00:00Z\"\n",
        )
        .expect("write");
        assert!(read_location_file(&file).is_err());
    }

    /// A current data root with one workspace, one nested request and a symlink.
    fn seeded_root(base: &Path) -> PathBuf {
        let root = base.join("current");
        std::fs::create_dir_all(root.join("default").join("folder")).expect("create");
        std::fs::write(root.join("workspaces.toml"), "registry").expect("write");
        std::fs::write(
            root.join("default").join("folder").join("a.request.toml"),
            "request body",
        )
        .expect("write");
        #[cfg(unix)]
        std::os::unix::fs::symlink(base, root.join("link")).expect("symlink");
        root
    }

    fn active_at(base: &Path, root: PathBuf) -> ResolvedDataRoot {
        ResolvedDataRoot {
            paths: DataRootPaths::new(root, base.join("local"), base.join("logs")),
            source: DataRootSource::Default,
            default_root: base.join("home").join("beam"),
            location_file: Some(base.join("config").join("data-location.toml")),
            warning: None,
        }
    }

    #[test]
    fn classifies_picked_folders() {
        let dir = tempdir().expect("tempdir");
        let base = dir.path();
        let current = seeded_root(base);

        assert_eq!(classify_target(&current, &current), Ok(TargetKind::Current));
        assert_eq!(
            classify_target(&current, &base.join("new")),
            Ok(TargetKind::Empty)
        );

        let empty = base.join("empty");
        std::fs::create_dir(&empty).expect("create");
        std::fs::write(empty.join(".DS_Store"), "").expect("write");
        assert_eq!(classify_target(&current, &empty), Ok(TargetKind::Empty));

        let existing = base.join("existing");
        std::fs::create_dir(&existing).expect("create");
        std::fs::write(existing.join("workspaces.toml"), "").expect("write");
        assert_eq!(
            classify_target(&current, &existing),
            Ok(TargetKind::ExistingData)
        );

        let other = base.join("other");
        std::fs::create_dir(&other).expect("create");
        std::fs::write(other.join("notes.txt"), "").expect("write");
        assert!(classify_target(&current, &other).is_err());

        assert!(classify_target(&current, &current.join("default")).is_err());
        assert!(classify_target(&current, base).is_err());
        assert!(classify_target(&current, Path::new("relative")).is_err());

        let file = base.join("file");
        std::fs::write(&file, "").expect("write");
        assert!(classify_target(&current, &file).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn classifies_a_symlink_to_the_current_root_as_current() {
        let dir = tempdir().expect("tempdir");
        let current = seeded_root(dir.path());
        let alias = dir.path().join("alias");
        std::os::unix::fs::symlink(&current, &alias).expect("symlink");
        assert_eq!(classify_target(&current, &alias), Ok(TargetKind::Current));
    }

    #[test]
    fn move_copies_data_records_the_target_and_keeps_the_source() {
        let dir = tempdir().expect("tempdir");
        let base = dir.path();
        let active = active_at(base, seeded_root(base));
        let target = base.join("synced");

        apply_change(&active, &target, DataRootChange::Move).expect("move");

        let target = std::fs::canonicalize(&target).expect("canonical");
        assert_eq!(
            std::fs::read_to_string(target.join("default/folder/a.request.toml")).expect("read"),
            "request body"
        );
        assert!(target.join("workspaces.toml").is_file());
        assert!(!target.join("link").exists(), "symlinks are skipped");
        assert!(active.paths.root.join("workspaces.toml").is_file());
        let recorded = read_location_file(active.location_file.as_deref().unwrap())
            .expect("read")
            .expect("present");
        assert_eq!(recorded.data_root, target);
    }

    #[test]
    fn failed_move_records_nothing() {
        let dir = tempdir().expect("tempdir");
        let base = dir.path();
        let mut active = active_at(base, seeded_root(base));
        // A data root that is gone makes the copy fail.
        active.paths.root = base.join("vanished");

        assert!(apply_change(&active, &base.join("target"), DataRootChange::Move).is_err());
        assert!(!active.location_file.as_deref().unwrap().exists());
    }

    #[cfg(unix)]
    #[test]
    fn failed_move_leaves_the_target_empty_and_reusable() {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = tempdir().expect("tempdir");
        let base = dir.path();
        let active = active_at(base, seeded_root(base));
        let unreadable = active
            .paths
            .root
            .join("default")
            .join("folder")
            .join("a.request.toml");
        std::fs::set_permissions(&unreadable, std::fs::Permissions::from_mode(0o000))
            .expect("lock file");
        let target = base.join("target");

        let result = apply_change(&active, &target, DataRootChange::Move);
        std::fs::set_permissions(&unreadable, std::fs::Permissions::from_mode(0o644))
            .expect("unlock file");

        assert!(result.is_err());
        assert!(!active.location_file.as_deref().unwrap().exists());
        assert_eq!(std::fs::read_dir(&target).expect("target").count(), 0);
        assert_eq!(
            classify_target(&active.paths.root, &target),
            Ok(TargetKind::Empty)
        );
    }

    #[test]
    fn use_existing_and_start_empty_record_the_target() {
        let dir = tempdir().expect("tempdir");
        let base = dir.path();
        let active = active_at(base, seeded_root(base));
        let location_file = active.location_file.clone().unwrap();

        let existing = base.join("existing");
        std::fs::create_dir(&existing).expect("create");
        std::fs::write(existing.join("workspaces.toml"), "").expect("write");
        apply_change(&active, &existing, DataRootChange::UseExisting).expect("use existing");
        let recorded = read_location_file(&location_file)
            .expect("read")
            .expect("present");
        assert_eq!(
            recorded.data_root,
            std::fs::canonicalize(&existing).unwrap()
        );

        let fresh = base.join("fresh");
        apply_change(&active, &fresh, DataRootChange::StartEmpty).expect("start empty");
        assert!(fresh.is_dir());
        let recorded = read_location_file(&location_file)
            .expect("read")
            .expect("present");
        assert_eq!(recorded.data_root, std::fs::canonicalize(&fresh).unwrap());
    }

    #[test]
    fn change_must_match_what_the_folder_holds() {
        let dir = tempdir().expect("tempdir");
        let base = dir.path();
        let active = active_at(base, seeded_root(base));
        assert!(apply_change(&active, &base.join("new"), DataRootChange::UseExisting).is_err());
        assert!(!active.location_file.as_deref().unwrap().exists());
    }

    #[test]
    fn switching_to_the_default_root_clears_the_location_file() {
        let dir = tempdir().expect("tempdir");
        let base = dir.path();
        let active = active_at(base, seeded_root(base));
        let location_file = active.location_file.clone().unwrap();
        write_location_file(&location_file, &active.paths.root).expect("write");

        apply_change(&active, &active.default_root, DataRootChange::Move).expect("move");
        assert!(!location_file.exists());
        assert!(active.default_root.join("workspaces.toml").is_file());
    }

    #[test]
    fn portable_mode_refuses_changes() {
        let dir = tempdir().expect("tempdir");
        let base = dir.path();
        let mut active = active_at(base, seeded_root(base));
        active.source = DataRootSource::Portable;
        assert!(apply_change(&active, &base.join("new"), DataRootChange::Move).is_err());
    }
}
