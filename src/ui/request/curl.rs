use super::super::*;

impl BeamView {
    pub(in crate::ui) fn apply_curl_plan(request: &mut RequestAuthoringState, plan: CurlPlan) {
        request.method = plan.method;
        request.url = plan.url;
        request.headers = plan.headers;
        request.query_params = plan.query;
        request.body = plan.body;
        request.auth = plan.auth;
        request.ensure_trailing_empty_row();
    }

    pub(in crate::ui) fn import_curl_from_url_input(
        &mut self,
        value: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !is_curl(value) {
            return false;
        }

        let plan = match parse_curl(value) {
            Ok(plan) => plan,
            Err(error) => {
                window.push_notification(format!("Could not parse cURL command: {error}"), cx);
                return true;
            }
        };

        Self::apply_curl_plan(&mut self.request, plan);
        self.rebuild_request_param_inputs(window, cx);
        self.rebuild_request_header_inputs(window, cx);
        self.sync_request_auth_inputs(window, cx);

        let url = self.request.url.clone();
        self.url_input.update(cx, |input, cx| {
            input.set_value(url, window, cx);
            input.focus(window, cx);
        });

        self.sync_graphql_editor(window, cx);
        let body_language = body_editor_language(&self.request.body);
        let body_text = body_editor_text(&self.request.body);
        self.request_body_editor.update(cx, |input, cx| {
            input.set_highlighter(body_language, cx);
            input.set_value(body_text, window, cx);
        });

        self.show_invalid_url_border = false;
        self.schedule_request_save(cx);
        cx.notify();
        true
    }

    pub(in crate::ui) fn resubscribe_request_url_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dismiss_url_completion(cx);
        let editor = self.url_input.clone();
        self.request_url_cursor_sub = Some(cx.observe(&editor, |this, editor, cx| {
            this.dismiss_url_completion_if_cursor_moved(editor.read(cx).cursor(), cx);
        }));
        self.request_url_editor_change_sub = Some(cx.subscribe_in(
            &editor,
            window,
            move |this, _, ev: &InputEvent, window, cx| match ev {
                InputEvent::Blur => this.dismiss_url_completion(cx),
                InputEvent::Change => {
                    let value = this.url_input.read(cx).text().to_string();
                    if this.import_curl_from_url_input(&value, window, cx) {
                        return;
                    }
                    // `update_url_completion` notifies when the popup changes. Beyond that,
                    // this view draws the send button and the invalid-url border from the URL.
                    let send_state_before = this.send_button_state_for_view();
                    let border_before = this.show_invalid_url_border;
                    this.request.url = value;
                    this.show_invalid_url_border = false;
                    this.schedule_request_save(cx);
                    this.update_url_completion(window, cx);
                    if border_before || this.send_button_state_for_view() != send_state_before {
                        cx.notify();
                    }
                }
                InputEvent::PressEnter { .. } => {
                    // Enter belongs to the popup while it is showing; otherwise it sends.
                    if this.url_completion_active() {
                        this.accept_url_completion(None, window, cx);
                        return;
                    }
                    let value = this.url_input.read(cx).value().to_string();
                    if this.import_curl_from_url_input(&value, window, cx) {
                        return;
                    }
                    this.request.url = value;
                    this.schedule_request_save(cx);
                    this.handle_send_or_cancel_action(window, cx);
                    cx.notify();
                }
                _ => {}
            },
        ));
    }
}

impl BeamView {
    pub(in crate::ui) fn quote_shell_arg(value: &str) -> String {
        format!("'{}'", value.replace('\'', "'\\''"))
    }

    pub(in crate::ui) fn build_curl_for_request(&self, request_id: Ulid) -> Option<String> {
        // The selected request may have edits waiting for autosave.
        let (method, mut url, params, headers, body) =
            if self.shell.workspace_tree.selected_request_id() == Some(request_id) {
                let request = &self.request;
                (
                    request.method,
                    request.url.clone(),
                    &request.query_params,
                    &request.headers,
                    &request.body,
                )
            } else {
                let pane = self.shell.request_pane_data.get(&request_id)?;
                (
                    pane.method,
                    pane.url.clone(),
                    &pane.query_params,
                    &pane.headers,
                    &pane.body,
                )
            };
        let query_pairs: Vec<String> = params
            .iter()
            .filter(|param| param.enabled && !param.name.trim().is_empty())
            .map(|param| format!("{}={}", param.name.trim(), param.value.trim()))
            .collect();
        if !query_pairs.is_empty() {
            let joiner = if url.contains('?') { "&" } else { "?" };
            url.push_str(joiner);
            url.push_str(&query_pairs.join("&"));
        }

        let mut parts = vec![
            "curl".to_string(),
            "-X".to_string(),
            Self::method_label(method).to_owned(),
            Self::quote_shell_arg(&url),
        ];

        for header in headers
            .iter()
            .filter(|header| header.enabled && !header.name.trim().is_empty())
        {
            parts.push("-H".to_string());
            parts.push(Self::quote_shell_arg(&format!(
                "{}: {}",
                header.name.trim(),
                header.value
            )));
        }

        if !super::body::uses_request_body(method) {
            return Some(parts.join(" "));
        }

        let body_payload = match body {
            BodyConfig::None => None,
            BodyConfig::Raw { text, .. } | BodyConfig::Json { text } | BodyConfig::Xml { text } => {
                (!text.is_empty()).then_some(text.clone())
            }
            BodyConfig::Graphql {
                query,
                variables_json,
            } => {
                let mut payload = String::new();
                payload.push_str("{\"query\":");
                payload.push_str(&serde_json::to_string(query).ok()?);
                if let Some(variables) = variables_json.as_ref().filter(|v| !v.trim().is_empty()) {
                    payload.push_str(",\"variables\":");
                    if serde_json::from_str::<serde_json::Value>(variables).is_ok() {
                        payload.push_str(variables);
                    } else {
                        payload.push_str(&serde_json::to_string(variables).ok()?);
                    }
                }
                payload.push('}');
                Some(payload)
            }
            BodyConfig::FormUrlEncoded { fields } | BodyConfig::Multipart { fields } => {
                let payload = fields
                    .iter()
                    .filter(|field| !field.name.trim().is_empty())
                    .map(|field| format!("{}={}", field.name.trim(), field.value))
                    .collect::<Vec<_>>()
                    .join("&");
                (!payload.is_empty()).then_some(payload)
            }
        };

        if let Some(payload) = body_payload {
            parts.push("--data-raw".to_string());
            parts.push(Self::quote_shell_arg(&payload));
        }

        Some(parts.join(" "))
    }

    pub(in crate::ui) fn copy_request_as_curl_from_tree_node(
        &mut self,
        request_id: Ulid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(curl) = self.build_curl_for_request(request_id) else {
            window.push_notification("Unable to build cURL command for this request.", cx);
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(curl));
    }
}

#[cfg(test)]
mod tests {
    use super::BeamView;
    use crate::importers::parse_curl;
    use crate::models::{AuthConfig, BodyConfig, HttpMethod};
    use crate::request_authoring::RequestAuthoringState;

    #[test]
    fn apply_curl_plan_replaces_current_request_authoring_fields() {
        let mut request = RequestAuthoringState {
            method: HttpMethod::Delete,
            url: "https://old.example.com".to_string(),
            ..RequestAuthoringState::default()
        };
        let plan = parse_curl(
            r#"curl -X POST -u user:pass -H 'X-Test: yes' -H 'Content-Type: application/json' -d '{"ok":true}' https://new.example.com/items"#,
        )
        .unwrap();

        BeamView::apply_curl_plan(&mut request, plan);

        assert_eq!(request.method, HttpMethod::Post);
        assert_eq!(request.url, "https://new.example.com/items");
        assert_eq!(
            request.auth,
            AuthConfig::Basic {
                username: Some("user".to_string()),
                password: Some("pass".to_string()),
            }
        );
        assert!(
            request.headers.iter().any(|header| {
                header.name == "X-Test" && header.value == "yes" && header.enabled
            })
        );
        assert_eq!(
            request.body,
            BodyConfig::Json {
                text: r#"{"ok":true}"#.to_string(),
            }
        );
        assert!(
            request
                .headers
                .last()
                .is_some_and(|header| header.name.is_empty() && header.value.is_empty())
        );
        assert!(
            request
                .query_params
                .last()
                .is_some_and(|param| param.name.is_empty() && param.value.is_empty())
        );
    }
}
