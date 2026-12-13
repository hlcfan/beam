use super::super::*;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{
    IconName,
    input::Escape,
    resizable::{ResizableState, v_resizable},
};

pub(in crate::ui) const FOCUS_SHORTCUT: &str = if cfg!(target_os = "macos") {
    "shift-cmd-v"
} else {
    "ctrl-shift-v"
};
pub(in crate::ui) const ZOOM_SHORTCUT: &str = if cfg!(target_os = "macos") {
    "shift-cmd-m"
} else {
    "ctrl-shift-m"
};

#[derive(Default)]
pub(in crate::ui) struct GraphqlPane {
    pub(in crate::ui) editor: Option<Entity<EditorState>>,
    subscription: Option<Subscription>,
    editors: HashMap<Ulid, Entity<EditorState>>,
    editor_order: Vec<Ulid>,
    pub(in crate::ui) layouts: HashMap<Ulid, Layout>,
    label: String,
    invalid: bool,
}

pub(in crate::ui) struct Layout {
    maximized: bool,
    split: Entity<ResizableState>,
}

pub(in crate::ui) fn register_highlights() {
    // GPUI Kit includes the GraphQL grammar without a highlight query.
    let registry = gpui_kit::component::highlighter::LanguageRegistry::singleton();
    if let Some(mut config) = registry.language("graphql") {
        config.highlights = include_str!("graphql/highlights.scm").into();
        registry.register("graphql", &config);
    }
}

pub(in crate::ui) fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new(FOCUS_SHORTCUT, FocusGraphqlVariables, Some("GraphqlBody")),
        KeyBinding::new(ZOOM_SHORTCUT, ZoomGraphqlVariables, Some("GraphqlBody")),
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
        let id = self.graphql_request_id();
        let cached = self.graphql.take_editor(id);
        let BodyConfig::Graphql { variables_json, .. } = &self.request.body else {
            return;
        };
        let text = variables_json.as_deref().unwrap_or_default();
        self.graphql.update_label(text);
        let wrap = self.shell.theme.wrap_body_editor;
        let indent = Self::editor_wrapping_indent(self.shell.theme.wrapping_indent);
        let editor = if let Some(editor) = cached.filter(|editor| {
            let value = editor.read(cx).value();
            value.as_ref() == text || (text.is_empty() && value.trim().is_empty())
        }) {
            editor.update(cx, |input, cx| {
                input.set_soft_wrap(wrap, window, cx);
                input.set_wrapping_indent(indent, window, cx);
            });
            editor
        } else {
            cx.new(|cx| {
                EditorState::new(window, cx)
                    .language("json")
                    .line_number(true)
                    .searchable(true)
                    .soft_wrap(wrap)
                    .wrapping_indent(indent)
                    .tab_size(TabSize {
                        tab_size: 2,
                        hard_tabs: false,
                    })
                    .placeholder("Enter a JSON object...")
                    .default_value(text.to_owned())
            })
        };
        Self::insert_editor_cache_entry(
            &mut self.graphql.editors,
            &mut self.graphql.editor_order,
            super::editor::BODY_EDITOR_CACHE_CAP,
            id,
            editor.clone(),
        );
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
        self.graphql.layouts.entry(id).or_insert_with(|| Layout {
            maximized: false,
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
        let full = layout.maximized;
        let header = h_flex()
            .id("graphql-variables")
            .test_support()
            .w_full()
            .flex_shrink_0()
            .px_2()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .text_color(if self.graphql.invalid {
                        cx.theme().danger
                    } else {
                        cx.theme().muted_foreground
                    })
                    .child(self.graphql.label.clone()),
            )
            .child(
                Button::new("graphql-zoom")
                    .small()
                    .ghost()
                    .cursor_pointer()
                    .icon(if full {
                        IconName::Minimize
                    } else {
                        IconName::Maximize
                    })
                    .tooltip_with_action(
                        if full {
                            "Restore variables (Esc)"
                        } else {
                            "Maximize variables"
                        },
                        &ZoomGraphqlVariables,
                        Some("GraphqlBody"),
                    )
                    .on_click(cx.listener(|this, _, window, cx| this.zoom_variables(window, cx))),
            );
        let container = v_flex()
            .size_full()
            .min_h_0()
            .overflow_hidden()
            .id("graphql-body")
            .test_support()
            .key_context("GraphqlBody")
            .on_action(
                cx.listener(move |this, _: &FocusGraphqlVariables, window, cx| {
                    if let Some(editor) = &this.graphql.editor {
                        if !full && editor.focus_handle(cx).is_focused(window) {
                            this.focus_body_editor(window, cx);
                        } else {
                            editor.update(cx, |input, cx| input.focus(window, cx));
                        }
                    }
                }),
            )
            .on_action(cx.listener(|this, _: &ZoomGraphqlVariables, window, cx| {
                this.zoom_variables(window, cx)
            }))
            .on_action(cx.listener(move |this, _: &Escape, window, cx| {
                if full {
                    this.zoom_variables(window, cx)
                } else {
                    cx.propagate()
                }
            }));
        let variables =
            v_flex().size_full().min_h_0().child(header).child(
                div()
                    .id("graphql-variables-editor")
                    .test_support()
                    .flex_1()
                    .min_h_0()
                    .child(self.render_body_input(
                        self.graphql.editor.as_ref().expect("GraphQL editor"),
                        cx,
                    )),
            );
        if full {
            return container.child(variables).into_any_element();
        }
        let font_size = cx.theme().font_size;
        container
            .child(
                v_resizable("graphql-split")
                    .with_state(&layout.split)
                    .child(
                        resizable_panel()
                            .flex_basis(relative(0.7))
                            .size_range(rems(1.5).to_pixels(font_size)..Pixels::MAX)
                            .child(self.render_body_input(&self.request_body_editor, cx)),
                    )
                    .child(
                        resizable_panel()
                            .flex_basis(relative(0.3))
                            .size_range(rems(3.25).to_pixels(font_size)..Pixels::MAX)
                            .child(variables),
                    ),
            )
            .into_any_element()
    }

    fn zoom_variables(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.graphql_request_id();
        let Some(layout) = self.graphql.layouts.get_mut(&id) else {
            return;
        };
        layout.maximized = !layout.maximized;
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
                    .is_some_and(|layout| layout.maximized)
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
    pub(in crate::ui) fn remove_request(&mut self, id: Ulid) {
        self.layouts.remove(&id);
        self.take_editor(id);
    }

    fn take_editor(&mut self, id: Ulid) -> Option<Entity<EditorState>> {
        let editor = self.editors.remove(&id)?;
        self.editor_order.retain(|key| *key != id);
        Some(editor)
    }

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

    #[test]
    fn graphql_query_uses_theme_syntax_colors() {
        use gpui_kit::base::input::Rope;
        use gpui_kit::component::highlighter::{HighlightTheme, SyntaxHighlighter};

        super::register_highlights();
        let query = r#"query FindUser($id: ID!) {
          profile: user(id: $id, limit: 5, search: "Ada") @include(if: true) {
            ...Details
          }
        }
        # Profile
        fragment Details on User { name }"#;
        let body = BodyConfig::Graphql {
            query: query.into(),
            variables_json: None,
        };
        let mut highlighter = SyntaxHighlighter::new(super::body_editor_language(&body));
        assert_eq!(highlighter.language().as_ref(), "graphql");
        assert!(highlighter.update(None, &Rope::from(query), None));
        for theme in [
            HighlightTheme::default_light(),
            HighlightTheme::default_dark(),
        ] {
            let styles = highlighter.styles(&(0..query.len()), theme.as_ref());
            for (token, capture) in [
                ("query", "keyword"),
                ("FindUser", "title"),
                ("$id", "variable.special"),
                ("ID", "type"),
                ("profile", "string.special.symbol"),
                ("user", "constructor"),
                ("name", "function"),
                ("include", "constant"),
                ("limit", "attribute"),
                ("5", "number"),
                ("\"Ada\"", "string"),
                ("true", "boolean"),
                ("# Profile", "comment"),
                ("fragment", "keyword"),
                ("Details", "title"),
            ] {
                let offset = query.find(token).expect("token in query");
                let (_, style) = styles
                    .iter()
                    .find(|(range, _)| range.contains(&offset))
                    .expect("token style");
                let expected = theme
                    .style
                    .syntax
                    .style(capture)
                    .unwrap_or_else(|| panic!("missing {capture}"));
                assert_eq!(style, &expected, "{token}");
            }
        }
    }
}
