use super::update::UpdatePhase;
use super::*;
use crate::data_location::DataRootChange;

/// What a pending restart applies, so a failure is reported where it started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RestartReason {
    Update,
    DataFolder,
}

pub(super) struct PendingRestart {
    command_id: String,
    reason: RestartReason,
}

impl BeamView {
    /// Saves the open request, queues `final_command` behind it, and restarts
    /// once the worker finishes `final_command`.
    pub(super) fn restart_after(
        &mut self,
        final_command: AppCommand,
        reason: RestartReason,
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
        if let Some((request_id, pane_data)) = self.sync_selected_request_pane_data() {
            self.refresh_active_request_cache();
            let request_file = self.build_request_snapshot_for_save(request_id, pane_data)?;
            self.publish_app_command(AppCommand::SaveRequest {
                request_file,
                command_id: next_command_id(),
            })?;
        }
        let command_id = final_command.command_id().to_string();
        self.publish_app_command(final_command)?;
        self.pending_request_save_due_at = None;
        self.pending_restart = Some(PendingRestart { command_id, reason });
        Ok(())
    }

    /// Moves to or switches to `target` as the data root, then restarts.
    pub(super) fn change_data_root(
        &mut self,
        target: PathBuf,
        change: DataRootChange,
        cx: &mut Context<Self>,
    ) {
        let command = AppCommand::ChangeDataRoot {
            target,
            change,
            command_id: next_command_id(),
        };
        self.data_folder_error = self.restart_after(command, RestartReason::DataFolder).err();
        cx.notify();
    }

    pub(super) fn restart_pending(&self, reason: RestartReason) -> bool {
        self.pending_restart
            .as_ref()
            .is_some_and(|pending| pending.reason == reason)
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
            RestartReason::DataFolder => {
                self.data_folder_error = Some(error);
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
