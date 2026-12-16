use super::super::*;
use crate::data_location::{self, DataFolder, ResolvedDataRoot};
use crate::models::UpdateChannel;
use crate::ui::update::{AppUpdater, UpdatePhase};
use data::DataFolderChoice;
mod data;
#[cfg(test)]
mod tests;
mod update;
use gpui_kit::component::{
    IndexPath, Size, StyleSized,
    combobox::{Combobox, ComboboxEvent, ComboboxState},
    searchable_list::SearchableVec,
    select::{Select, SelectEvent, SelectState},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SettingsSection {
    Theme,
    Editor,
    Data,
    Update,
}

pub(in crate::ui) struct SettingsDialogView {
    beam_view: Entity<BeamView>,
    selected_section: SettingsSection,
    theme_combobox: Entity<ComboboxState<SearchableVec<SharedString>>>,
    font_size_select: Entity<SelectState<Vec<SharedString>>>,
    wrapping_indent_select: Entity<SelectState<Vec<SharedString>>>,
    html_response_view_select: Entity<SelectState<Vec<SharedString>>>,
    updater: Entity<AppUpdater>,
    update_channel_select: Entity<SelectState<Vec<SharedString>>>,
    data_root: ResolvedDataRoot,
    data_folder_choice: Option<DataFolderChoice>,
    /// Why the last picked folder cannot be used, shown under that folder.
    data_folder_pick_error: Option<(DataFolder, String)>,
    _subscriptions: Vec<Subscription>,
}

impl SettingsDialogView {
    pub(in crate::ui) fn new(
        beam_view: Entity<BeamView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let active_theme_name = cx.theme().theme_name().clone();
        let theme_options: Vec<SharedString> = ThemeRegistry::global(cx)
            .sorted_themes()
            .into_iter()
            .map(|theme| theme.name.clone())
            .collect();
        let selected = theme_options
            .iter()
            .position(|name| *name == active_theme_name)
            .map(|row| IndexPath::default().row(row))
            .into_iter()
            .collect();
        let theme_combobox = cx.new(|cx| {
            ComboboxState::new(SearchableVec::new(theme_options), selected, window, cx)
                .searchable(true)
        });
        let theme_subscription = cx.subscribe_in(&theme_combobox, window, |_, _, event, _, cx| {
            let ComboboxEvent::Change(values) = event else {
                return;
            };
            if let Some(theme_name) = values.first() {
                BeamView::apply_named_theme(theme_name.clone(), cx);
                cx.notify();
            }
        });
        let theme_observer = cx.observe_global_in::<Theme>(window, |this, window, cx| {
            let active_theme_name = cx.theme().theme_name().clone();
            if this.theme_combobox.read(cx).selected_value().as_ref() != Some(&active_theme_name) {
                this.theme_combobox.update(cx, |state, cx| {
                    state.set_selected_values(&[active_theme_name], window, cx);
                });
            }
        });
        let wrapping_indent = beam_view.read(cx).shell.theme.wrapping_indent;
        let font_size = beam_view.read(cx).shell.theme.font_size;
        let font_size_options = [AppFontSize::Small, AppFontSize::Medium, AppFontSize::Large];
        let font_size_selected = font_size_options
            .iter()
            .position(|option| *option == font_size);
        let font_size_select = cx.new(|cx| {
            SelectState::new(
                font_size_options
                    .into_iter()
                    .map(|option| SharedString::from(option.label()))
                    .collect::<Vec<_>>(),
                font_size_selected.map(|row| IndexPath::default().row(row)),
                window,
                cx,
            )
        });
        let font_size_subscription =
            cx.subscribe_in(&font_size_select, window, |this, _, event, window, cx| {
                let SelectEvent::Confirm(Some(value)) = event else {
                    return;
                };
                if let Some(font_size) =
                    [AppFontSize::Small, AppFontSize::Medium, AppFontSize::Large]
                        .into_iter()
                        .find(|option| option.label() == value.as_ref())
                {
                    this.beam_view.update(cx, |this, cx| {
                        this.apply_font_size_setting(font_size, window, cx);
                    });
                    cx.notify();
                }
            });
        let options = [AppWrappingIndent::Same, AppWrappingIndent::None];
        let selected = options.iter().position(|option| *option == wrapping_indent);
        let wrapping_indent_select = cx.new(|cx| {
            SelectState::new(
                options
                    .into_iter()
                    .map(|option| SharedString::from(option.to_string()))
                    .collect::<Vec<_>>(),
                selected.map(|row| IndexPath::default().row(row)),
                window,
                cx,
            )
        });
        let subscription = cx.subscribe_in(
            &wrapping_indent_select,
            window,
            |this, _, event, window, cx| {
                let SelectEvent::Confirm(Some(value)) = event else {
                    return;
                };
                if let Ok(indent) = value.parse::<AppWrappingIndent>() {
                    this.beam_view.update(cx, |this, cx| {
                        this.apply_wrapping_indent_setting(indent, window, cx);
                    });
                    cx.notify();
                }
            },
        );
        let html_response_view = beam_view.read(cx).shell.theme.html_response_view;
        let html_response_view_select = cx.new(|cx| {
            SelectState::new(
                AppHtmlResponseView::ALL
                    .into_iter()
                    .map(|option| SharedString::from(option.to_string()))
                    .collect::<Vec<_>>(),
                AppHtmlResponseView::ALL
                    .iter()
                    .position(|option| *option == html_response_view)
                    .map(|row| IndexPath::default().row(row)),
                window,
                cx,
            )
        });
        let html_response_view_subscription = cx.subscribe_in(
            &html_response_view_select,
            window,
            |this, _, event, window, cx| {
                let SelectEvent::Confirm(Some(value)) = event else {
                    return;
                };
                if let Ok(view) = value.parse::<AppHtmlResponseView>() {
                    this.beam_view.update(cx, |this, cx| {
                        this.apply_html_response_view_setting(view, window, cx);
                    });
                    cx.notify();
                }
            },
        );
        let updater = beam_view.read(cx).updater.clone();
        let update_channel = updater.read(cx).channel;
        let update_channel_select = cx.new(|cx| {
            SelectState::new(
                [UpdateChannel::Release, UpdateChannel::Nightly]
                    .into_iter()
                    .map(|channel| SharedString::from(channel.label()))
                    .collect::<Vec<_>>(),
                Some(
                    IndexPath::default().row(usize::from(update_channel == UpdateChannel::Nightly)),
                ),
                window,
                cx,
            )
        });
        let channel_subscription =
            cx.subscribe_in(&update_channel_select, window, |this, _, event, _, cx| {
                let SelectEvent::Confirm(Some(value)) = event else {
                    return;
                };
                if let Some(channel) = [UpdateChannel::Release, UpdateChannel::Nightly]
                    .into_iter()
                    .find(|channel| channel.label() == value.as_ref())
                {
                    this.updater
                        .update(cx, |updater, cx| updater.select_channel(channel, cx));
                }
            });
        let updater_subscription = cx.observe_in(&updater, window, |this, _, window, cx| {
            let channel = this.updater.read(cx).channel;
            if this
                .update_channel_select
                .read(cx)
                .selected_value()
                .map(|value| value.as_ref())
                != Some(channel.label())
            {
                this.update_channel_select.update(cx, |state, cx| {
                    state.set_selected_index(
                        Some(
                            IndexPath::default()
                                .row(usize::from(channel == UpdateChannel::Nightly)),
                        ),
                        window,
                        cx,
                    );
                });
            }
            cx.notify();
        });
        Self {
            theme_combobox,
            font_size_select,
            wrapping_indent_select,
            html_response_view_select,
            updater,
            update_channel_select,
            data_root: data_location::active().clone(),
            data_folder_choice: None,
            data_folder_pick_error: None,
            _subscriptions: vec![
                theme_subscription,
                theme_observer,
                font_size_subscription,
                subscription,
                html_response_view_subscription,
                channel_subscription,
                updater_subscription,
            ],
            beam_view,
            selected_section: SettingsSection::Theme,
        }
    }

    pub(super) fn set_section(&mut self, section: SettingsSection, cx: &mut Context<Self>) {
        self.selected_section = section;
        cx.notify();
    }
}

impl Render for SettingsDialogView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (auto_format_response, wrap_body_editor) = {
            let beam_view = self.beam_view.read(cx);
            (
                beam_view.shell.theme.auto_format_response,
                beam_view.shell.theme.wrap_body_editor,
            )
        };
        let mut right_panel = v_flex().w_full().min_w_0().gap_3();
        match self.selected_section {
            SettingsSection::Update => {
                right_panel = right_panel.child(self.render_update_panel(cx));
            }
            SettingsSection::Data => {
                right_panel = right_panel.child(self.render_data_panel(cx));
            }
            SettingsSection::Theme => {
                right_panel = right_panel
                    .child(div().text_sm().font_semibold().child("Theme"))
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("Choose a theme. The selected theme is also available from the system menu."),
                    )
                    .child(
                        div()
                            .w(px(320.0))
                            .input_h(Size::Medium)
                            .flex_shrink_0()
                            .child(
                                Combobox::new(&self.theme_combobox)
                                    .w_full()
                                    .cursor_pointer()
                                    .placeholder("Select theme")
                                    .search_placeholder("Search themes…")
                                    .menu_max_h(px(220.0)),
                            ),
                    )
                    .child(div().mt_4().text_sm().font_semibold().child("Font size"))
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("Choose the app font scale for the interface."),
                    )
                    .child(
                        div()
                            .w(px(320.0))
                            .input_h(Size::Medium)
                            .flex_shrink_0()
                            .child(
                                Select::new(&self.font_size_select)
                                    .w_full()
                                    .cursor_pointer()
                                    .accessibility_label("Font size"),
                            ),
                    );
            }
            SettingsSection::Editor => {
                let auto_format_beam_view = self.beam_view.clone();
                let wrap_body_editor_beam_view = self.beam_view.clone();
                right_panel = right_panel
                    .child(
                        h_flex()
                            .items_start()
                            .justify_between()
                            .gap_3()
                            .child(
                                v_flex()
                                    .flex_1()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_semibold()
                                            .child("Editor soft wrap"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child("Wraps long lines in the editor."),
                                    ),
                            )
                            .child(
                                Switch::new("settings-wrap-body-editor")
                                    .cursor_pointer()
                                    .checked(wrap_body_editor)
                                    .on_click(cx.listener(move |_, checked: &bool, window, cx| {
                                        wrap_body_editor_beam_view.update(cx, |this, cx| {
                                            this.apply_wrap_body_editor_setting(*checked, window, cx);
                                        });
                                    })),
                            ),
                    )
                    .child(
                        v_flex()
                            .mt_4()
                            .gap_1()
                            .child(div().text_sm().font_semibold().child("Wrapping indent"))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Same keeps the original line’s indentation; None starts at the left edge."),
                            ),
                    )
                    .child(
                        div()
                            .w(px(320.0))
                            .input_h(Size::Medium)
                            .flex_shrink_0()
                            .child(
                                Select::new(&self.wrapping_indent_select)
                                    .w_full()
                                    .cursor_pointer()
                                    .accessibility_label("Wrapping indent"),
                            ),
                    )
                    .child(
                        h_flex()
                            .mt_4()
                            .items_start()
                            .justify_between()
                            .child(
                                v_flex()
                                    .flex_1()
                                    .gap_1()
                                    .child(div().text_sm().font_semibold().child("Auto format response"))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child("Automatically formats the response body after a request completes."),
                                    ),
                            )
                            .child(
                                Switch::new("settings-auto-format-response")
                                    .cursor_pointer()
                                    .checked(auto_format_response)
                                    .on_click(cx.listener(move |_, checked: &bool, window, cx| {
                                        auto_format_beam_view.update(cx, |this, cx| {
                                            this.apply_auto_format_response_setting(
                                                *checked, window, cx,
                                            );
                                        });
                                    })),
                            ),
                    )
                    .child(
                        v_flex()
                            .mt_4()
                            .gap_1()
                            .child(div().text_sm().font_semibold().child("HTML response"))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Choose how to display responses that return HTML."),
                            ),
                    )
                    .child(
                        div()
                            .w(px(320.0))
                            .input_h(Size::Medium)
                            .flex_shrink_0()
                            .child(
                                Select::new(&self.html_response_view_select)
                                    .w_full()
                                    .cursor_pointer()
                                    .accessibility_label("HTML response"),
                            ),
                    );
            }
        }

        v_flex()
            .w_full()
            .h(px(520.0))
            .p_3()
            .gap_3()
            .child(
                h_flex()
                    .w_full()
                    .h_full()
                    .gap_3()
                    .child(
                        v_flex()
                            .w(px(220.0))
                            .flex_shrink_0()
                            .h_full()
                            .rounded(px(8.0))
                            .border_1()
                            .border_color(cx.theme().border)
                            .bg(cx.theme().background)
                            .p_2()
                            .gap_1()
                            .child(
                                ListItem::new("settings-section-theme")
                                    .w_full()
                                    .cursor_pointer()
                                    .rounded(px(8.0))
                                    .px_2()
                                    .py_1()
                                    .selected(self.selected_section == SettingsSection::Theme)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.selected_section = SettingsSection::Theme;
                                        cx.notify();
                                    }))
                                    .child("Appearance"),
                            )
                            .child(
                                ListItem::new("settings-section-editor")
                                    .w_full()
                                    .cursor_pointer()
                                    .rounded(px(8.0))
                                    .px_2()
                                    .py_1()
                                    .selected(self.selected_section == SettingsSection::Editor)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.selected_section = SettingsSection::Editor;
                                        cx.notify();
                                    }))
                                    .child("Editor"),
                            )
                            .child(
                                ListItem::new("settings-section-data")
                                    .w_full()
                                    .cursor_pointer()
                                    .rounded(px(8.0))
                                    .px_2()
                                    .py_1()
                                    .selected(self.selected_section == SettingsSection::Data)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.selected_section = SettingsSection::Data;
                                        cx.notify();
                                    }))
                                    .child("Data"),
                            )
                            .child(
                                ListItem::new("settings-section-update")
                                    .w_full()
                                    .cursor_pointer()
                                    .rounded_md()
                                    .px_2()
                                    .py_1()
                                    .selected(self.selected_section == SettingsSection::Update)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.selected_section = SettingsSection::Update;
                                        this.updater.update(cx, |updater, cx| updater.check(cx));
                                        cx.notify();
                                    }))
                                    .child("Update"),
                            ),
                    )
                    .child(
                        div()
                            .id("settings-section-content")
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .overflow_y_scroll()
                            .rounded(px(8.0))
                            .border_1()
                            .border_color(cx.theme().border)
                            .bg(cx.theme().background)
                            .p_3()
                            .child(right_panel),
                    ),
            )
            .into_any_element()
    }
}
