use super::*;
use crate::data_location::{
    DataFolder, DataRootChange, DataRootSource, TargetKind, classify_target,
};
use gpui_kit::base::TestSupportExt as _;
use std::path::Path;

/// A picked folder waiting for the user to confirm the switch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct DataFolderChoice {
    pub(super) folder: DataFolder,
    pub(super) target: PathBuf,
    pub(super) kind: TargetKind,
}

/// Element ids for one movable folder's row.
struct FolderIds {
    path: &'static str,
    open: &'static str,
    change: &'static str,
    /// The "Use default folder" button. Only the data folder has one.
    reset: Option<&'static str>,
}

impl SettingsDialogView {
    pub(super) fn render_data_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let data_root = &self.data_root;
        let (changing, restart_error) = {
            let beam_view = self.beam_view.read(cx);
            (
                beam_view.data_folder_change_pending(),
                beam_view.data_folder_error.clone(),
            )
        };

        v_flex()
            .w_full()
            .min_w_0()
            .gap_4()
            .when(data_root.source == DataRootSource::Portable, |panel| {
                panel.child(muted_note(
                    "Beam is running in portable mode. Data is stored next to the app.",
                    cx,
                ))
            })
            .child(self.render_movable_folder(
                DataFolder::Data,
                changing,
                restart_error.as_ref(),
                cx,
            ))
            .child(self.render_movable_folder(
                DataFolder::Local,
                changing,
                restart_error.as_ref(),
                cx,
            ))
            .child(folder_row(
                "settings-logs-folder-path",
                "Logs folder",
                "Application logs.",
                &data_root.paths.logs_root,
                h_flex().child(open_folder_button(
                    "settings-open-logs-folder",
                    &data_root.paths.logs_root,
                )),
                cx,
            ))
            .into_any_element()
    }

    /// The row for `folder`, followed by its confirmation, progress and error.
    fn render_movable_folder(
        &self,
        folder: DataFolder,
        changing: Option<DataFolder>,
        restart_error: Option<&(DataFolder, String)>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (title, description, ids) = match folder {
            DataFolder::Data => (
                "Data folder",
                "Workspaces, requests and environments.",
                FolderIds {
                    path: "settings-data-folder-path",
                    open: "settings-open-data-folder",
                    change: "settings-change-data-folder",
                    reset: Some("settings-reset-data-folder"),
                },
            ),
            DataFolder::Local => (
                "Local data folder",
                "Request history, response cache and app settings.",
                FolderIds {
                    path: "settings-local-data-folder-path",
                    open: "settings-open-local-data-folder",
                    change: "settings-change-local-data-folder",
                    reset: None,
                },
            ),
        };
        let root = self.data_root.root(folder);
        let source = self.data_root.source_of(folder);
        let working = changing == Some(folder);
        let change_blocked = source == DataRootSource::Portable
            || changing.is_some()
            || self.data_folder_choice.is_some();
        let choice = self
            .data_folder_choice
            .clone()
            .filter(|choice| choice.folder == folder);
        let error = [self.data_folder_pick_error.as_ref(), restart_error]
            .into_iter()
            .flatten()
            .find(|(error_folder, _)| *error_folder == folder)
            .map(|(_, error)| error.clone());

        let actions = h_flex()
            .gap_2()
            .child(open_folder_button(ids.open, root))
            .child(
                Button::new(ids.change)
                    .outline()
                    .cursor_pointer()
                    .label("Change…")
                    .disabled(change_blocked)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.pick_data_folder(folder, window, cx);
                    })),
            );

        v_flex()
            .w_full()
            .min_w_0()
            .gap_2()
            .child(
                folder_row(ids.path, title, description, root, actions, cx).when_some(
                    ids.reset.filter(|_| source == DataRootSource::Custom),
                    |row, reset| {
                        row.child(
                            h_flex().child(
                                Button::new(reset)
                                    .ghost()
                                    .small()
                                    .cursor_pointer()
                                    .label("Use default folder")
                                    .disabled(change_blocked)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let default_root =
                                            this.data_root.default_of(folder).to_path_buf();
                                        this.choose_data_folder(folder, default_root, cx);
                                    })),
                            ),
                        )
                    },
                ),
            )
            .when_some(choice, |section, choice| {
                section.child(self.render_data_folder_confirmation(choice, working, cx))
            })
            .when(working, |section| {
                section.child(muted_note("Saving changes and restarting…", cx))
            })
            .when_some(error, |section, error| {
                section.child(div().text_sm().text_color(cx.theme().danger).child(error))
            })
    }

    fn render_data_folder_confirmation(
        &self,
        choice: DataFolderChoice,
        working: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let current = self.data_root.root(choice.folder).display().to_string();
        let (title, body) = match (choice.folder, choice.kind) {
            (DataFolder::Data, TargetKind::ExistingData) => (
                "Switch to the Beam data in this folder?",
                format!(
                    "Beam restarts and opens the workspaces stored there. Your current data stays in {current}."
                ),
            ),
            (DataFolder::Data, _) => (
                "Move your data to this folder?",
                format!(
                    "Beam copies your workspaces there and restarts. The current folder stays at {current}; delete it yourself when you no longer need it."
                ),
            ),
            (DataFolder::Local, TargetKind::ExistingData) => (
                "Switch to the local data in this folder?",
                format!(
                    "Beam restarts and uses the history, response cache and app settings stored there. Your current local data stays in {current}."
                ),
            ),
            (DataFolder::Local, _) => (
                "Move your local data to this folder?",
                format!(
                    "Beam copies your history, response cache and app settings there and restarts. The current folder stays at {current}; delete it yourself when you no longer need it."
                ),
            ),
        };
        let mut actions = h_flex().gap_2().justify_end().child(
            Button::new("settings-cancel-data-folder")
                .ghost()
                .cursor_pointer()
                .label("Cancel")
                .disabled(working)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.data_folder_choice = None;
                    cx.notify();
                })),
        );
        let folder = choice.folder;
        let confirm = |id: &'static str, label: &'static str, change: DataRootChange| {
            let target = choice.target.clone();
            Button::new(id)
                .cursor_pointer()
                .label(label)
                .disabled(working)
                .on_click(cx.listener(move |this, _, _, cx| {
                    let target = target.clone();
                    this.beam_view.update(cx, |beam, cx| {
                        beam.change_data_root(folder, target, change, cx);
                    });
                }))
        };
        match choice.kind {
            TargetKind::ExistingData => {
                actions = actions.child(
                    confirm(
                        "settings-use-data-folder",
                        "Switch and restart",
                        DataRootChange::UseExisting,
                    )
                    .primary()
                    .loading(working),
                );
            }
            _ => {
                actions = actions
                    .child(
                        confirm(
                            "settings-start-empty-data-folder",
                            "Start empty",
                            DataRootChange::StartEmpty,
                        )
                        .outline(),
                    )
                    .child(
                        confirm(
                            "settings-move-data-folder",
                            "Move and restart",
                            DataRootChange::Move,
                        )
                        .primary()
                        .loading(working),
                    );
            }
        }

        v_flex()
            .id("settings-data-folder-confirmation")
            .w_full()
            .min_w_0()
            .gap_2()
            .p_3()
            .rounded(px(8.0))
            .border_1()
            .border_color(cx.theme().border)
            .child(div().text_sm().font_semibold().child(title))
            .child(path_field(
                "settings-data-folder-target",
                &choice.target,
                cx,
            ))
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(body),
            )
            .child(actions)
            .test_support()
    }

    fn pick_data_folder(
        &mut self,
        folder: DataFolder,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let Some(target) = paths.into_iter().next() else {
                return;
            };
            this.update(cx, |this, cx| this.choose_data_folder(folder, target, cx))
                .ok();
        })
        .detach();
    }

    /// Checks `target` for `folder` and, when it can be used, asks the user to
    /// confirm.
    pub(super) fn choose_data_folder(
        &mut self,
        folder: DataFolder,
        target: PathBuf,
        cx: &mut Context<Self>,
    ) {
        self.data_folder_choice = None;
        self.data_folder_pick_error = None;
        self.beam_view
            .update(cx, |beam, _| beam.data_folder_error = None);
        match classify_target(&self.data_root, folder, &target) {
            Ok(TargetKind::Current) => {
                self.data_folder_pick_error =
                    Some((folder, "Beam already uses this folder.".into()));
            }
            Ok(kind) => {
                self.data_folder_choice = Some(DataFolderChoice {
                    folder,
                    target,
                    kind,
                })
            }
            Err(error) => self.data_folder_pick_error = Some((folder, error)),
        }
        cx.notify();
    }
}

fn folder_row(
    id: &'static str,
    title: &'static str,
    description: &'static str,
    path: &Path,
    actions: impl IntoElement,
    cx: &App,
) -> Div {
    v_flex()
        .w_full()
        .min_w_0()
        .gap_1()
        .child(div().text_sm().font_semibold().child(title))
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(description),
        )
        .child(
            h_flex()
                .mt_1()
                .w_full()
                .min_w_0()
                .gap_2()
                .items_center()
                .child(path_field(id, path, cx))
                .child(actions),
        )
}

/// A read-only path. Long paths lose their middle; the tooltip shows the full path.
fn path_field(id: &'static str, path: &Path, cx: &App) -> impl IntoElement {
    let full_path: SharedString = path.display().to_string().into();
    let tooltip = full_path.clone();
    div()
        .id(id)
        .flex_1()
        .min_w_0()
        .input_h(Size::Medium)
        .flex()
        .items_center()
        .px_2()
        .rounded(px(6.0))
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().muted)
        .text_sm()
        .child(
            div()
                .w_full()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis_middle()
                .child(full_path),
        )
        .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
        .test_support()
}

fn open_folder_button(id: &'static str, path: &Path) -> Button {
    let path = path.to_path_buf();
    Button::new(id)
        .outline()
        .cursor_pointer()
        .label("Open")
        .disabled(!path.is_dir())
        .on_click(move |_, _, cx| cx.open_with_system(&path))
}

fn muted_note(text: &'static str, cx: &App) -> impl IntoElement {
    div()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(text)
}
