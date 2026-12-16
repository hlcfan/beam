use super::*;
use crate::data_location::{
    DataFolder, DataRootChange, DataRootSource, TargetKind, classify_target,
};
use gpui_kit::base::TestSupportExt as _;
use std::path::Path;

/// A picked folder waiting for the user to confirm the switch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct DataFolderChoice {
    pub(super) target: PathBuf,
    pub(super) kind: TargetKind,
}

impl SettingsDialogView {
    pub(super) fn render_data_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let data_root = &self.data_root;
        let portable = data_root.source == DataRootSource::Portable;
        let (working, restart_error) = {
            let beam_view = self.beam_view.read(cx);
            (
                beam_view.data_folder_change_pending().is_some(),
                beam_view.data_folder_error.clone().map(|(_, error)| error),
            )
        };
        let error = self.data_folder_pick_error.clone().or(restart_error);
        let change_blocked = portable || working || self.data_folder_choice.is_some();

        let data_actions = h_flex()
            .gap_2()
            .child(open_folder_button(
                "settings-open-data-folder",
                &data_root.paths.root,
            ))
            .child(
                Button::new("settings-change-data-folder")
                    .outline()
                    .cursor_pointer()
                    .label("Change…")
                    .disabled(change_blocked)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.pick_data_folder(window, cx);
                    })),
            );

        v_flex()
            .w_full()
            .min_w_0()
            .gap_4()
            .child(
                folder_row(
                    "settings-data-folder-path",
                    "Data folder",
                    "Workspaces, requests and environments.",
                    &data_root.paths.root,
                    data_actions,
                    cx,
                )
                .when(portable, |row| {
                    row.child(muted_note(
                        "Beam is running in portable mode. Data is stored next to the app.",
                        cx,
                    ))
                })
                .when(data_root.source == DataRootSource::Custom, |row| {
                    row.child(
                        h_flex().child(
                            Button::new("settings-reset-data-folder")
                                .ghost()
                                .small()
                                .cursor_pointer()
                                .label("Use default folder")
                                .disabled(change_blocked)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let default_root = this.data_root.default_root.clone();
                                    this.choose_data_folder(default_root, cx);
                                })),
                        ),
                    )
                }),
            )
            .when_some(self.data_folder_choice.clone(), |panel, choice| {
                panel.child(self.render_data_folder_confirmation(choice, working, cx))
            })
            .when(working, |panel| {
                panel.child(muted_note("Saving changes and restarting…", cx))
            })
            .when_some(error, |panel, error| {
                panel.child(div().text_sm().text_color(cx.theme().danger).child(error))
            })
            .child(folder_row(
                "settings-local-data-folder-path",
                "Local data folder",
                "Request history, response cache and app settings.",
                &data_root.paths.local_root,
                h_flex().child(open_folder_button(
                    "settings-open-local-data-folder",
                    &data_root.paths.local_root,
                )),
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

    fn render_data_folder_confirmation(
        &self,
        choice: DataFolderChoice,
        working: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let current = self.data_root.paths.root.display().to_string();
        let (title, body) = match choice.kind {
            TargetKind::ExistingData => (
                "Switch to the Beam data in this folder?",
                format!(
                    "Beam restarts and opens the workspaces stored there. Your current data stays in {current}."
                ),
            ),
            _ => (
                "Move your data to this folder?",
                format!(
                    "Beam copies your workspaces there and restarts. The current folder stays at {current}; delete it yourself when you no longer need it."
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
        let confirm = |id: &'static str, label: &'static str, change: DataRootChange| {
            let target = choice.target.clone();
            Button::new(id)
                .cursor_pointer()
                .label(label)
                .disabled(working)
                .on_click(cx.listener(move |this, _, _, cx| {
                    let target = target.clone();
                    this.beam_view.update(cx, |beam, cx| {
                        beam.change_data_root(DataFolder::Data, target, change, cx);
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

    fn pick_data_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
            this.update(cx, |this, cx| this.choose_data_folder(target, cx))
                .ok();
        })
        .detach();
    }

    /// Checks `target` and, when it can be used, asks the user to confirm.
    pub(super) fn choose_data_folder(&mut self, target: PathBuf, cx: &mut Context<Self>) {
        self.data_folder_choice = None;
        self.data_folder_pick_error = None;
        self.beam_view
            .update(cx, |beam, _| beam.data_folder_error = None);
        match classify_target(&self.data_root, DataFolder::Data, &target) {
            Ok(TargetKind::Current) => {
                self.data_folder_pick_error = Some("Beam already uses this folder.".into());
            }
            Ok(kind) => self.data_folder_choice = Some(DataFolderChoice { target, kind }),
            Err(error) => self.data_folder_pick_error = Some(error),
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
