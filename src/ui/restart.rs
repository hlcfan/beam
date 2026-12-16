use super::update::UpdatePhase;
use super::*;
use crate::data_location::{DataFolder, DataRootChange};

/// What a pending restart applies, so a failure is reported where it started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RestartReason {
    Update,
    DataFolder(DataFolder),
}

pub(super) struct PendingRestart {
    command_id: String,
    reason: RestartReason,
}

impl BeamView {
    /// Moves to or switches to `target` as the data root or local root, then
    /// restarts. The open request is saved by the same worker command, so a
    /// failed save leaves both folders unchanged.
    pub(super) fn change_data_root(
        &mut self,
        folder: DataFolder,
        target: PathBuf,
        change: DataRootChange,
        cx: &mut Context<Self>,
    ) {
        let result = self.restart_after(RestartReason::DataFolder(folder), |save_first| {
            vec![AppCommand::ChangeDataRoot {
                folder,
                target,
                change,
                save_first: save_first.map(Box::new),
                command_id: next_command_id(),
            }]
        });
        self.data_folder_error = result.err().map(|error| (folder, error));
        cx.notify();
    }

    /// Takes a snapshot of the open request, publishes the commands `commands`
    /// builds from it, and restarts once the worker finishes the last of them.
    pub(super) fn restart_after(
        &mut self,
        reason: RestartReason,
        commands: impl FnOnce(Option<RequestFile>) -> Vec<AppCommand>,
    ) -> Result<(), String> {
        if self.pending_restart.is_some() {
            return Err("A restart is already in progress.".into());
        }
        if self
            .request_execution_states
            .values()
            .any(|state| state.cancel_tx.is_some())
        {
            return Err("Wait for active requests to finish before restarting.".into());
        }
        let open_request = match self.sync_selected_request_pane_data() {
            Some((request_id, pane_data)) => {
                self.refresh_active_request_cache();
                Some(self.build_request_snapshot_for_save(request_id, pane_data)?)
            }
            None => None,
        };
        let commands = commands(open_request);
        let command_id = commands
            .last()
            .map(|command| command.command_id().to_string())
            .ok_or("Nothing to run before restarting.")?;
        for command in commands {
            self.publish_app_command(command)?;
        }
        self.pending_request_save_due_at = None;
        self.pending_restart = Some(PendingRestart { command_id, reason });
        Ok(())
    }

    /// The folder a pending restart is changing, if any.
    pub(super) fn data_folder_change_pending(&self) -> Option<DataFolder> {
        match self.pending_restart.as_ref()?.reason {
            RestartReason::DataFolder(folder) => Some(folder),
            RestartReason::Update => None,
        }
    }

    pub(super) fn handle_restart_event(&mut self, event: &AppEvent, cx: &mut Context<Self>) {
        let Some(pending) = self.pending_restart.as_ref() else {
            return;
        };
        match event {
            AppEvent::SyncCompleted { command_id, .. } if *command_id == pending.command_id => {
                self.pending_restart = None;
                relaunch(cx);
            }
            // Only the data root command's own result counts for a data folder
            // change: an earlier command failing does not stop it from running.
            AppEvent::SyncFailed { command_id, .. }
                if matches!(pending.reason, RestartReason::DataFolder(_))
                    && *command_id != pending.command_id => {}
            AppEvent::SyncFailed {
                command_id, error, ..
            } => {
                let reason = pending.reason;
                let error = if *command_id == pending.command_id {
                    error.clone()
                } else {
                    format!("Could not save changes before restarting: {error}")
                };
                self.pending_restart = None;
                self.report_restart_failure(reason, error, cx);
            }
            _ => {}
        }
    }

    fn report_restart_failure(
        &mut self,
        reason: RestartReason,
        error: String,
        cx: &mut Context<Self>,
    ) {
        match reason {
            RestartReason::Update => self.updater.update(cx, |updater, cx| {
                updater.phase = UpdatePhase::Installed;
                updater.error = Some(error);
                cx.notify();
            }),
            RestartReason::DataFolder(folder) => {
                self.data_folder_error = Some((folder, error));
                cx.notify();
            }
        }
    }
}

/// Restarts Beam. gpui relaunches with `open <path>`, which starts a `.app`
/// bundle normally but opens a bare executable, such as a `cargo` build, in
/// Terminal. A bare executable on macOS is therefore started again directly,
/// once this process has exited, with the same arguments and environment.
fn relaunch(cx: &mut App) {
    #[cfg(target_os = "macos")]
    if let Ok(exe) = std::env::current_exe()
        && app_bundle(&exe).is_none()
    {
        match spawn_direct_relaunch(&exe) {
            Ok(()) => {
                cx.quit();
                return;
            }
            Err(error) => log::error!("direct relaunch failed, using gpui restart: {error}"),
        }
    }
    cx.restart();
}

#[cfg(target_os = "macos")]
fn spawn_direct_relaunch(exe: &std::path::Path) -> std::io::Result<()> {
    use std::os::unix::process::CommandExt as _;
    use std::process::{Command, Stdio};

    const SCRIPT: &str = r#"while kill -0 "$0" 2>/dev/null; do sleep 0.1; done; exec "$@""#;
    Command::new("/bin/sh")
        .arg("-c")
        .arg(SCRIPT)
        .arg(std::process::id().to_string())
        .arg(exe)
        .args(std::env::args_os().skip(1))
        .stdin(Stdio::null())
        .process_group(0)
        .spawn()
        .map(|_| ())
}

/// The `.app` bundle that holds `exe`, if any.
#[cfg(any(target_os = "macos", test))]
fn app_bundle(exe: &std::path::Path) -> Option<&std::path::Path> {
    exe.ancestors()
        .find(|ancestor| ancestor.extension().is_some_and(|ext| ext == "app"))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::app_bundle;

    #[test]
    fn finds_the_bundle_around_an_app_executable() {
        assert_eq!(
            app_bundle(Path::new("/Applications/Beam.app/Contents/MacOS/beam")),
            Some(Path::new("/Applications/Beam.app"))
        );
    }

    #[test]
    fn bare_executables_have_no_bundle() {
        assert_eq!(app_bundle(Path::new("/repo/target/debug/beam")), None);
    }
}
