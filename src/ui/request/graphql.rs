use super::super::*;
use gpui_kit::component::{
    IconName,
    input::Escape,
    resizable::{ResizableState, v_resizable},
};

#[derive(Default)]
pub(in crate::ui) struct GraphqlPane {
    pub(in crate::ui) editor: Option<Entity<EditorState>>,
    subscription: Option<Subscription>,
    pub(in crate::ui) layouts: HashMap<Ulid, Layout>,
    height: Pixels,
    label: String,
    invalid: bool,
}

pub(in crate::ui) struct Layout {
    mode: Mode,
    split: Entity<ResizableState>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Mode {
    Closed,
    Split,
    Maximized,
}

pub(in crate::ui) fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-shift-v", ToggleGraphqlVariables, Some("GraphqlBody")),
        KeyBinding::new("ctrl-shift-m", ZoomGraphqlVariables, Some("GraphqlBody")),
    ]);
}

impl BeamView {
    pub(in crate::ui) fn sync_graphql_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.graphql.subscription = None;
        self.graphql.editor = None;
        let BodyConfig::Graphql { variables_json, .. } = &self.request.body else {
            return;
        };
        let text = variables_json.as_deref().unwrap_or_default();
        self.graphql.update_label(text);
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("json")
                .line_number(true)
                .searchable(true)
                .soft_wrap(self.shell.theme.wrap_body_editor)
                .wrapping_indent(Self::editor_wrapping_indent(
                    self.shell.theme.wrapping_indent,
                ))
                .tab_size(TabSize {
                    tab_size: 2,
                    hard_tabs: false,
                })
                .placeholder("Enter a JSON object...")
                .default_value(text.to_owned())
        });
        self.graphql.subscription = Some(cx.subscribe(
            &editor,
            |this, editor, event: &InputEvent, cx| {
                if !matches!(event, InputEvent::Change) {
                    return;
                }
                let BodyConfig::Graphql { variables_json, .. } = &mut this.request.body else {
                    return;
                };
                let text = editor.read(cx).text().to_string();
                if this.graphql.update_label(&text) {
                    cx.notify();
                }
                *variables_json = (!text.trim().is_empty()).then_some(text);
                this.schedule_request_save(cx);
            },
        ));
        self.graphql.editor = Some(editor);
        let id = self.graphql_request_id();
        self.graphql.layouts.entry(id).or_insert_with(|| Layout {
            mode: Mode::Closed,
            split: cx.new(|_| ResizableState::default()),
        });
    }

    pub(super) fn validate_graphql_variables(
        &mut self,
        body: &BodyConfig,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let BodyConfig::Graphql {
            variables_json: Some(text),
            ..
        } = body
        else {
            return true;
        };
        match variable_count(text) {
            Ok(_) => {
                if self.graphql.update_label(text) {
                    cx.notify();
                }
                true
            }
            Err(error) => {
                self.graphql.invalid = true;
                self.graphql.label = "Variables (invalid JSON object)".into();
                self.request.active_tab = RequestTab::Body;
                window.push_notification(
                    (
                        gpui_kit::component::notification::NotificationType::Error,
                        SharedString::from(format!(
                            "GraphQL variables must be a JSON object. {error}"
                        )),
                    ),
                    cx,
                );
                cx.notify();
                false
            }
        }
    }

    pub(super) fn render_graphql(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(layout) = self.graphql.layouts.get(&self.graphql_request_id()) else {
            return self.render_body_input(&self.request_body_editor, cx);
        };
        let mode = layout.mode;
        let open = mode != Mode::Closed;
        let compact = self.graphql.height < rems(14.).to_pixels(cx.theme().font_size);
        let full = open && (compact || mode == Mode::Maximized);
        let header = h_flex()
            .w_full()
            .flex_shrink_0()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(
                Button::new("graphql-variables")
                    .small()
                    .ghost()
                    .cursor_pointer()
                    .icon(Icon::default().path(if open {
                        "icons/chevron-down.svg"
                    } else {
                        "icons/chevron-right.svg"
                    }))
                    .label(self.graphql.label.clone())
                    .tooltip("Toggle variables (Ctrl+Shift+V)")
                    .when(self.graphql.invalid, |button| {
                        button.text_color(cx.theme().danger)
                    })
                    .on_click(
                        cx.listener(|this, _, window, cx| this.toggle_variables(false, window, cx)),
                    ),
            )
            .child(div().flex_1())
            .when(open && !compact, |row| {
                row.child(
                    Button::new("graphql-zoom")
                        .small()
                        .ghost()
                        .cursor_pointer()
                        .icon(if full {
                            IconName::Minimize
                        } else {
                            IconName::Maximize
                        })
                        .tooltip(if full {
                            "Restore variables (Esc)"
                        } else {
                            "Maximize variables (Ctrl+Shift+M)"
                        })
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.toggle_variables(true, window, cx)
                        })),
                )
            });
        let mut container = v_flex()
            .size_full()
            .min_h_0()
            .overflow_hidden()
            .relative()
            .key_context("GraphqlBody")
            .on_action(cx.listener(|this, _: &ToggleGraphqlVariables, window, cx| {
                this.toggle_variables(false, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ZoomGraphqlVariables, window, cx| {
                this.toggle_variables(true, window, cx)
            }))
            .on_action(cx.listener(move |this, _: &Escape, window, cx| {
                if open {
                    this.toggle_variables(full && !compact, window, cx)
                } else {
                    cx.propagate()
                }
            }));
        let view = cx.weak_entity();
        let height = self.graphql.height;
        container = container.child(
            canvas(
                move |bounds, window, _| {
                    if height != bounds.size.height {
                        let view = view.clone();
                        window.on_next_frame(move |_, cx| {
                            let _ = view.update(cx, |this, cx| {
                                this.graphql.height = bounds.size.height;
                                cx.notify();
                            });
                        });
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .size_full(),
        );
        let query = &self.request_body_editor;
        if !open {
            return container
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .child(self.render_body_input(query, cx)),
                )
                .child(header)
                .into_any_element();
        }
        let variables =
            v_flex()
                .size_full()
                .min_h_0()
                .child(header)
                .child(div().flex_1().min_h_0().child(
                    self.render_body_input(
                        self.graphql.editor.as_ref().expect("GraphQL editor"),
                        cx,
                    ),
                ));
        if full {
            return container.child(variables).into_any_element();
        }
        let min = rems(6.).to_pixels(cx.theme().font_size);
        container
            .child(
                v_resizable("graphql-split")
                    .with_state(&layout.split)
                    .child(
                        resizable_panel()
                            .size_range(min..Pixels::MAX)
                            .child(self.render_body_input(query, cx)),
                    )
                    .child(
                        resizable_panel()
                            .size((height * 0.3).max(min))
                            .size_range(min..Pixels::MAX)
                            .child(variables),
                    ),
            )
            .into_any_element()
    }

    fn toggle_variables(&mut self, zoom: bool, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.graphql_request_id();
        let Some(layout) = self.graphql.layouts.get_mut(&id) else {
            return;
        };
        layout.mode = match (layout.mode, zoom) {
            (Mode::Maximized, true) => Mode::Split,
            (_, true) => Mode::Maximized,
            (Mode::Closed, false) => Mode::Split,
            (_, false) => Mode::Closed,
        };
        self.focus_body_editor(window, cx);
        cx.notify();
    }

    pub(super) fn focus_body_editor(&self, window: &mut Window, cx: &mut Context<Self>) {
        let target = self
            .graphql
            .editor
            .as_ref()
            .filter(|_| {
                self.graphql
                    .layouts
                    .get(&self.graphql_request_id())
                    .is_some_and(|layout| layout.mode != Mode::Closed)
            })
            .unwrap_or(&self.request_body_editor);
        target.update(cx, |input, cx| input.focus(window, cx));
    }

    fn graphql_request_id(&self) -> Ulid {
        self.shell
            .workspace_tree
            .selected_request_id()
            .unwrap_or(Ulid::nil())
    }
}

impl GraphqlPane {
    fn update_label(&mut self, text: &str) -> bool {
        let (label, invalid) = match variable_count(text) {
            Ok(0) => ("Variables".into(), false),
            Ok(count) => (format!("Variables ({count})"), false),
            Err(_) if text.contains("{{") => ("Variables (template)".into(), false),
            Err(_) => ("Variables (invalid JSON object)".into(), true),
        };
        let changed = self.label != label || self.invalid != invalid;
        self.label = label;
        self.invalid = invalid;
        changed
    }
}

fn variable_count(text: &str) -> Result<usize, serde_json::Error> {
    if text.trim().is_empty() {
        return Ok(0);
    }
    serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(text)
        .map(|object| object.len())
}

#[cfg(test)]
mod tests {
    use super::{BodyConfig, EnvironmentVariable, RequestAuthoringState, variable_count};

    #[test]
    fn graphql_variables_require_an_object_after_interpolation() {
        assert_eq!(variable_count("  ").expect("empty"), 0);
        assert_eq!(variable_count(r#"{"a":0,"b":{"c":1}}"#).expect("object"), 2);
        for invalid in ["[]", "null", "true", "1", r#""test""#, "{", "{} {}"] {
            assert!(variable_count(invalid).is_err(), "{invalid}");
        }
        let request = RequestAuthoringState {
            method: crate::models::HttpMethod::Post,
            body: BodyConfig::Graphql {
                query: "query($id:Int!){user(id:$id){name}}".into(),
                variables_json: Some(r#"{"id":{{user_id}}}"#.into()),
            },
            ..Default::default()
        };
        let resolved = super::super::execution::resolve_request_variables(
            request,
            &[EnvironmentVariable {
                name: "user_id".into(),
                value: "42".into(),
                enabled: true,
                description: None,
            }],
        );
        let BodyConfig::Graphql {
            variables_json: Some(text),
            ..
        } = resolved.body
        else {
            panic!("variables")
        };
        assert_eq!(variable_count(&text).expect("resolved JSON"), 1);
        assert_eq!(text, r#"{"id":42}"#);
    }
}
