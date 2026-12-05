use super::super::*;

pub(in crate::ui) struct EnvironmentManagerDialogView {
    beam_view: Entity<BeamView>,
    /// Focus handle on the view's root element. Focus moves here when a focused
    /// variable input is dropped, so Escape keeps reaching the sheet or dialog.
    focus_handle: FocusHandle,
    workspace_paths: BeamPaths,
    options: Vec<(Ulid, String)>,
    environment_file_names: HashMap<Ulid, String>,
    selected_id: Option<Ulid>,
    active_environment_id: Option<Ulid>,
    show_environment_selector: bool,
    variables: Vec<EnvironmentVariable>,
    variable_display_order: Vec<usize>,
    environment_name_input: Entity<InputState>,
    variable_name_inputs: Vec<Entity<InputState>>,
    variable_value_inputs: Vec<Entity<InputState>>,
    variable_input_subscriptions: Vec<Subscription>,
    pending_variables_save_due_at: Option<Instant>,
    variables_save_task_scheduled: bool,
    variables_save_in_flight: bool,
    suppress_environment_name_change_events: bool,
    environment_name_input_subscription: Option<Subscription>,
    loaded_environment_name: Option<String>,
    pending_new_environment_command_id: Option<String>,
    error: Option<String>,
}

struct VariablesSave {
    name: String,
    rename: Option<AppCommand>,
    update: AppCommand,
}

impl EnvironmentManagerDialogView {
    fn sync_environment_options(
        &mut self,
        next_options: Vec<(Ulid, String)>,
        next_file_names: HashMap<Ulid, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let options_changed = self.options != next_options;
        let file_names_changed = self.environment_file_names != next_file_names;
        if options_changed {
            self.options = next_options;
        }
        if file_names_changed {
            self.environment_file_names = next_file_names;
        }

        let selected_exists = self
            .selected_id
            .is_some_and(|id| self.options.iter().any(|(option_id, _)| *option_id == id));
        if selected_exists {
            return options_changed || file_names_changed;
        }

        let previous_selection = self.selected_id;
        self.selected_id = self.options.first().map(|(id, _)| *id);
        if let Some(environment_id) = self.selected_id {
            self.load_variables(environment_id, window, cx);
            return true;
        }

        if previous_selection.is_none() && !options_changed && !file_names_changed {
            return false;
        }

        self.variables.clear();
        self.variable_display_order.clear();
        self.clear_variable_inputs(window, cx);
        self.loaded_environment_name = None;
        self.suppress_environment_name_change_events = true;
        self.environment_name_input.update(cx, |input, cx| {
            input.set_value(String::new(), window, cx);
        });
        self.suppress_environment_name_change_events = false;
        self.error = Some("No environment available to manage.".to_string());
        true
    }

    pub(in crate::ui) fn parse_environment_file(content: &str) -> Result<EnvironmentFile, String> {
        toml::from_str::<EnvironmentFile>(content)
            .map_err(|error| format!("Failed to parse environment file: {error}"))
    }

    pub(in crate::ui) fn new(
        beam_view: Entity<BeamView>,
        workspace_paths: BeamPaths,
        options: Vec<(Ulid, String)>,
        environment_file_names: HashMap<Ulid, String>,
        selected_id: Option<Ulid>,
        active_environment_id: Option<Ulid>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let environment_name_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Environment name"));
        let mut view = Self {
            beam_view,
            workspace_paths,
            options,
            environment_file_names,
            selected_id,
            active_environment_id,
            show_environment_selector: true,
            variables: Vec::new(),
            variable_display_order: Vec::new(),
            environment_name_input,
            variable_name_inputs: Vec::new(),
            variable_value_inputs: Vec::new(),
            variable_input_subscriptions: Vec::new(),
            pending_variables_save_due_at: None,
            variables_save_task_scheduled: false,
            variables_save_in_flight: false,
            suppress_environment_name_change_events: false,
            environment_name_input_subscription: None,
            loaded_environment_name: None,
            pending_new_environment_command_id: None,
            error: None,
            focus_handle: cx.focus_handle(),
        };
        cx.on_release(|this, cx| this.flush_pending_variables_save_on_release(cx))
            .detach();
        let environment_name_input_handle = view.environment_name_input.clone();
        view.environment_name_input_subscription = Some(cx.subscribe_in(
            &view.environment_name_input,
            window,
            move |this, _, ev: &InputEvent, _, cx| {
                if !matches!(ev, InputEvent::Change) {
                    return;
                }
                if this.suppress_environment_name_change_events || this.selected_id.is_none() {
                    return;
                }
                let _ = environment_name_input_handle.read(cx);
                this.error = None;
                this.schedule_variables_save(cx);
            },
        ));
        if let Some(environment_id) = view.selected_id {
            view.load_variables(environment_id, window, cx);
        } else {
            view.error = Some("No environment available to manage.".to_string());
        }
        view
    }

    pub(in crate::ui) fn new_for_sheet(
        beam_view: Entity<BeamView>,
        workspace_paths: BeamPaths,
        selected_option: Option<(Ulid, String, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (options, environment_file_names, selected_id) =
            if let Some((environment_id, label, file_name)) = selected_option {
                (
                    vec![(environment_id, label)],
                    HashMap::from([(environment_id, file_name)]),
                    Some(environment_id),
                )
            } else {
                (Vec::new(), HashMap::new(), None)
            };
        let mut view = Self::new(
            beam_view,
            workspace_paths,
            options,
            environment_file_names,
            selected_id,
            selected_id,
            window,
            cx,
        );
        view.show_environment_selector = false;
        // Sort only the sheet's initial presentation; edits keep their row positions.
        view.variable_display_order = sorted_variable_display_order(&view.variables);
        view
    }

    fn environment_file_path(&self, environment_id: Ulid) -> Option<PathBuf> {
        let file_name = self.environment_file_names.get(&environment_id)?;
        environment_file_path_for_workspace(&self.workspace_paths, file_name)
    }

    fn load_variables(
        &mut self,
        environment_id: Ulid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self.environment_file_path(environment_id) else {
            self.variables.clear();
            self.variable_display_order.clear();
            self.clear_variable_inputs(window, cx);
            self.error = Some("Environment file not found.".to_string());
            return;
        };
        let content = match fs::read_to_string(&path) {
            Ok(content) => content,
            Err(error) => {
                self.variables.clear();
                self.variable_display_order.clear();
                self.clear_variable_inputs(window, cx);
                self.error = Some(format!("Failed to read environment file: {error}"));
                return;
            }
        };
        let parsed = match Self::parse_environment_file(&content) {
            Ok(parsed) => parsed,
            Err(error) => {
                self.variables.clear();
                self.variable_display_order.clear();
                self.clear_variable_inputs(window, cx);
                self.error = Some(error);
                return;
            }
        };
        let environment_name = parsed.environment.name.clone();
        self.variables = parsed.variables;
        self.variable_display_order = (0..self.variables.len()).collect();
        self.loaded_environment_name = Some(environment_name.clone());
        self.rebuild_variable_inputs(window, cx);
        self.suppress_environment_name_change_events = true;
        self.environment_name_input.update(cx, |input, cx| {
            input.set_value(environment_name.clone(), window, cx);
        });
        self.suppress_environment_name_change_events = false;
        if let Some((_, label)) = self
            .options
            .iter_mut()
            .find(|(option_id, _)| *option_id == environment_id)
        {
            *label =
                Self::environment_option_label(&parsed.environment.name, parsed.environment.scope);
        }
        self.error = None;
    }

    fn next_default_environment_name(&self) -> String {
        let base_name = "New Environment";
        if !self
            .options
            .iter()
            .any(|(_, label)| label.eq_ignore_ascii_case(base_name))
        {
            return base_name.to_string();
        }
        let mut suffix = 2_u32;
        loop {
            let candidate = format!("{base_name} {suffix}");
            if !self
                .options
                .iter()
                .any(|(_, label)| label.eq_ignore_ascii_case(&candidate))
            {
                return candidate;
            }
            suffix += 1;
        }
    }

    fn add_environment(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let environment_name = self.next_default_environment_name();
        let command_id = next_command_id();
        let command = AppCommand::CreateEnvironment {
            name: environment_name,
            command_id: command_id.clone(),
        };
        let send_result = self
            .beam_view
            .update(cx, move |this, _| this.publish_app_command(command));
        match send_result {
            Ok(()) => {
                self.pending_new_environment_command_id = Some(command_id);
                self.error = None;
            }
            Err(error) => {
                self.pending_new_environment_command_id = None;
                self.error = Some(format!("Failed to queue environment creation: {error}"));
            }
        }
        cx.notify();
    }

    fn duplicate_selected_environment(&mut self, cx: &mut Context<Self>) {
        let Some(environment_id) = self.selected_id else {
            self.error = Some("No environment selected.".to_string());
            cx.notify();
            return;
        };
        // Queue unsaved edits first so the copy reflects what the dialog shows.
        if self.pending_variables_save_due_at.is_some() {
            self.pending_variables_save_due_at = Some(cx.background_executor().now());
            self.process_pending_variables_save(cx);
        }
        let command_id = next_command_id();
        let command = AppCommand::DuplicateEnvironment {
            environment_id,
            command_id: command_id.clone(),
        };
        let send_result = self
            .beam_view
            .update(cx, move |this, _| this.publish_app_command(command));
        match send_result {
            Ok(()) => {
                self.pending_new_environment_command_id = Some(command_id);
                self.error = None;
            }
            Err(error) => {
                self.pending_new_environment_command_id = None;
                self.error = Some(format!("Failed to queue environment duplication: {error}"));
            }
        }
        cx.notify();
    }

    fn focus_environment_name_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.environment_name_input.update(cx, |input, cx| {
            input.focus(window, cx);
            let cursor_end = input.value().encode_utf16().count() as u32;
            input.set_cursor_position(Position::new(0, cursor_end), window, cx);
        });
    }

    fn delete_selected_environment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(environment_id) = self.selected_id else {
            self.error = Some("No environment selected.".to_string());
            cx.notify();
            return;
        };
        let command = AppCommand::DeleteEnvironment {
            environment_id,
            command_id: next_command_id(),
        };
        let send_result = self
            .beam_view
            .update(cx, move |this, _| this.publish_app_command(command));
        if let Err(error) = send_result {
            self.error = Some(format!("Failed to queue environment deletion: {error}"));
            cx.notify();
            return;
        }

        self.options
            .retain(|(option_environment_id, _)| *option_environment_id != environment_id);
        self.environment_file_names.remove(&environment_id);
        self.pending_variables_save_due_at = None;
        self.variables_save_in_flight = false;
        self.selected_id = self.options.first().map(|(id, _)| *id);

        if let Some(next_environment_id) = self.selected_id {
            self.load_variables(next_environment_id, window, cx);
        } else {
            self.variables.clear();
            self.variable_display_order.clear();
            self.clear_variable_inputs(window, cx);
            self.loaded_environment_name = None;
            self.suppress_environment_name_change_events = true;
            self.environment_name_input.update(cx, |input, cx| {
                input.set_value(String::new(), window, cx);
            });
            self.suppress_environment_name_change_events = false;
            self.error = Some("No environment available to manage.".to_string());
        }
        cx.notify();
    }

    fn environment_option_label(name: &str, _scope: EnvironmentScope) -> String {
        name.to_string()
    }

    /// Drops the variable inputs. If one of them had focus, focus moves to the
    /// view's root, because nothing would hold focus once the input is gone.
    fn clear_variable_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let row_input_focused = self
            .variable_name_inputs
            .iter()
            .chain(&self.variable_value_inputs)
            .any(|input| input.focus_handle(cx).is_focused(window));
        if row_input_focused {
            self.focus_handle.focus(window, cx);
        }
        self.variable_name_inputs.clear();
        self.variable_value_inputs.clear();
        self.variable_input_subscriptions.clear();
    }

    fn rebuild_variable_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.clear_variable_inputs(window, cx);
        for index in 0..self.variables.len() {
            let key_value = self.variables[index].name.clone();
            let value_value = self.variables[index].value.clone();

            let key_input = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder("Key")
                    .default_value(key_value)
            });
            let value_input = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder("Value")
                    .default_value(value_value)
            });

            let key_input_handle = key_input.clone();
            let key_subscription = cx.subscribe_in(
                &key_input,
                window,
                move |this, _, ev: &InputEvent, _, cx| {
                    if !matches!(ev, InputEvent::Change) {
                        return;
                    }
                    if let Some(variable) = this.variables.get_mut(index) {
                        variable.name = key_input_handle.read(cx).value().to_string();
                        this.schedule_variables_save(cx);
                    }
                },
            );

            let value_input_handle = value_input.clone();
            let value_subscription = cx.subscribe_in(
                &value_input,
                window,
                move |this, _, ev: &InputEvent, _, cx| {
                    if !matches!(ev, InputEvent::Change) {
                        return;
                    }
                    if let Some(variable) = this.variables.get_mut(index) {
                        variable.value = value_input_handle.read(cx).value().to_string();
                        this.schedule_variables_save(cx);
                    }
                },
            );

            self.variable_name_inputs.push(key_input);
            self.variable_value_inputs.push(value_input);
            self.variable_input_subscriptions.push(key_subscription);
            self.variable_input_subscriptions.push(value_subscription);
        }
    }

    /// Debounces environment saves. Each edit pushes the due time back, and one timer task sleeps
    /// until the latest due time instead of waking on a fixed tick.
    fn schedule_variables_save_with_delay(&mut self, delay: Duration, cx: &mut Context<Self>) {
        if self.selected_id.is_none() {
            return;
        }
        self.pending_variables_save_due_at = Some(cx.background_executor().now() + delay);
        if self.variables_save_task_scheduled {
            return;
        }
        self.variables_save_task_scheduled = true;
        self.spawn_variables_save_task(cx);
    }

    fn schedule_variables_save(&mut self, cx: &mut Context<Self>) {
        self.schedule_variables_save_with_delay(Duration::from_millis(350), cx);
    }

    fn spawn_variables_save_task(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                let Ok(due_at) = this.update(cx, |this, _| this.pending_variables_save_due_at)
                else {
                    return;
                };
                let Some(due_at) = due_at else {
                    break;
                };
                let now = cx.background_executor().now();
                if now < due_at {
                    cx.background_executor().timer(due_at - now).await;
                    continue;
                }
                let keep_waiting = this
                    .update(cx, |this, cx| this.process_pending_variables_save(cx))
                    .unwrap_or(false);
                if !keep_waiting {
                    break;
                }
            }
            let _ = this.update(cx, |this, _| {
                this.variables_save_task_scheduled = false;
            });
        })
        .detach();
    }

    /// Saves the pending edits once their due time has passed. Returns true when the timer task
    /// should keep running because a later save is pending, such as a retry after backpressure.
    fn process_pending_variables_save(&mut self, cx: &mut Context<Self>) -> bool {
        if self.variables_save_in_flight {
            return false;
        }
        let Some(due_at) = self.pending_variables_save_due_at else {
            return false;
        };
        if cx.background_executor().now() < due_at {
            return true;
        }
        self.pending_variables_save_due_at = None;
        if self.selected_id.is_none() {
            return false;
        }
        let save = match self.build_variables_save(cx) {
            Ok(save) => save,
            Err(error) => {
                self.error = Some(error);
                cx.notify();
                return false;
            }
        };
        if let Some(rename_command) = save.rename {
            let rename_result = self
                .beam_view
                .update(cx, move |this, _| this.publish_app_command(rename_command));
            if let Err(error) = rename_result {
                self.variables_save_in_flight = false;
                self.error = Some(format!("Failed to queue environment rename: {error}"));
                cx.notify();
                return false;
            }
            self.loaded_environment_name = Some(save.name);
        }
        let command = save.update;
        let send_result = self
            .beam_view
            .update(cx, move |this, _| this.publish_app_command(command));
        self.variables_save_in_flight = false;
        self.error = send_result.err().map(|error| {
            if error.starts_with("Backpressure:") {
                self.pending_variables_save_due_at =
                    Some(cx.background_executor().now() + Duration::from_millis(100));
            }
            format!("Failed to queue environment save: {error}")
        });
        cx.notify();
        self.pending_variables_save_due_at.is_some()
    }

    fn build_variables_save(&self, cx: &App) -> Result<VariablesSave, String> {
        let environment_id = self
            .selected_id
            .ok_or_else(|| "No environment selected.".to_string())?;
        let name = self
            .environment_name_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        if name.is_empty() {
            return Err("Environment name cannot be empty.".to_string());
        }
        let variables: Vec<EnvironmentVariable> = self
            .variables
            .iter()
            .filter(|variable| !variable.name.trim().is_empty())
            .cloned()
            .collect();
        let rename = self
            .loaded_environment_name
            .as_deref()
            .is_some_and(|loaded| loaded != name.as_str())
            .then(|| AppCommand::RenameEnvironment {
                environment_id,
                new_name: name.clone(),
                command_id: next_command_id(),
            });
        let update = AppCommand::UpdateEnvironmentVariables {
            environment_id,
            variables,
            command_id: next_command_id(),
        };
        Ok(VariablesSave {
            name,
            rename,
            update,
        })
    }

    /// Queues a pending save when the view is released, so closing the dialog does not drop edits
    /// that are still waiting for the debounce. The send is deferred because the release can run
    /// inside an update of `BeamView`, which already holds its own lease.
    fn flush_pending_variables_save_on_release(&mut self, cx: &mut App) {
        if self.pending_variables_save_due_at.is_none() || self.variables_save_in_flight {
            return;
        }
        let Ok(save) = self.build_variables_save(cx) else {
            return;
        };
        let beam_view = self.beam_view.clone();
        cx.defer(move |cx| {
            beam_view.update(cx, |this, _| {
                if let Some(rename) = save.rename {
                    let _ = this.publish_app_command(rename);
                }
                let _ = this.publish_app_command(save.update);
            });
        });
    }

    fn add_variable(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.variable_display_order.push(self.variables.len());
        self.variables.push(EnvironmentVariable {
            name: String::new(),
            value: String::new(),
            enabled: true,
            description: None,
        });
        self.rebuild_variable_inputs(window, cx);
        self.schedule_variables_save(cx);
        cx.notify();
    }

    fn remove_variable(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.variables.len() {
            return;
        }
        self.variables.remove(index);
        remove_variable_from_display_order(&mut self.variable_display_order, index);
        self.rebuild_variable_inputs(window, cx);
        self.schedule_variables_save(cx);
        cx.notify();
    }

    pub(in crate::ui) fn refresh_from_snapshot(
        &mut self,
        workspace_paths: BeamPaths,
        options: Vec<(Ulid, String)>,
        environment_file_names: HashMap<Ulid, String>,
        active_environment_id: Option<Ulid>,
        latest_upsert: Option<(Ulid, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.workspace_paths = workspace_paths;
        let active_environment_changed = self.active_environment_id != active_environment_id;
        self.active_environment_id = active_environment_id;
        let mut should_notify =
            self.sync_environment_options(options, environment_file_names, window, cx);
        if let Some((environment_id, command_id)) = latest_upsert {
            if self.pending_new_environment_command_id.as_deref() == Some(command_id.as_str())
                && self
                    .options
                    .iter()
                    .any(|(option_id, _)| *option_id == environment_id)
            {
                self.pending_new_environment_command_id = None;
                self.selected_id = Some(environment_id);
                self.load_variables(environment_id, window, cx);
                self.focus_environment_name_input(window, cx);
                should_notify = true;
            }
        }
        if should_notify {
            cx.notify();
        } else if active_environment_changed {
            cx.notify();
        }
    }
}

fn sorted_variable_display_order(variables: &[EnvironmentVariable]) -> Vec<usize> {
    let mut order: Vec<_> = (0..variables.len()).collect();
    order.sort_by_cached_key(|&index| variables[index].name.to_lowercase());
    order
}

fn remove_variable_from_display_order(order: &mut Vec<usize>, index: usize) {
    order.retain(|&row| row != index);
    for row in order {
        if *row > index {
            *row -= 1;
        }
    }
}

impl Render for EnvironmentManagerDialogView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let environment_name_has_selection = !self
            .environment_name_input
            .read(cx)
            .selected_range()
            .is_empty();
        let has_selected_environment = self.selected_id.is_some();
        let selected_label = self.selected_id.and_then(|id| {
            self.options
                .iter()
                .find(|(environment_id, _)| *environment_id == id)
                .map(|(_, label)| label.clone())
        });
        let mut variables_panel = v_flex().h_full().w_full().gap_3();
        variables_panel =
            variables_panel.child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(div().text_sm().font_semibold().child(
                        selected_label.unwrap_or_else(|| "No environment selected".to_string()),
                    ))
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1()
                            .when(self.show_environment_selector, |actions| {
                                actions.child(
                                    Button::new("duplicate-selected-environment")
                                        .small()
                                        .ghost()
                                        .cursor_pointer()
                                        .label("Duplicate")
                                        .disabled(self.selected_id.is_none())
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.duplicate_selected_environment(cx);
                                        })),
                                )
                            })
                            .child(
                                Button::new("delete-selected-environment")
                                    .small()
                                    .ghost()
                                    .cursor_pointer()
                                    .label("Delete")
                                    .disabled(self.selected_id.is_none())
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.delete_selected_environment(window, cx);
                                    })),
                            ),
                    ),
            );
        variables_panel = variables_panel.child(
            h_flex().w_full().items_center().gap_2().child(
                Input::new(&self.environment_name_input)
                    .w_full()
                    .focus_bordered(false)
                    .context_menu({
                        move |menu, _, cx| {
                            build_text_edit_context_menu(
                                menu,
                                environment_name_has_selection,
                                cx.theme().muted_foreground,
                            )
                        }
                    }),
            ),
        );
        if let Some(error) = &self.error {
            variables_panel = variables_panel.child(
                div()
                    .text_xs()
                    .text_color(cx.theme().danger_foreground)
                    .child(error.clone()),
            );
        }
        let mut variables_rows = v_flex().w_full().gap_1().child(
            h_flex()
                .w_full()
                .items_center()
                .gap_2()
                .px_2()
                .py_1()
                .text_xs()
                .font_semibold()
                .text_color(cx.theme().muted_foreground)
                .child(div().w(px(28.0)).child("On"))
                .child(div().w(px(180.0)).child("Key"))
                .child(div().flex_1().child("Value"))
                .child(div().w(px(28.0))),
        );
        variables_rows = variables_rows.child(if self.variables.is_empty() {
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .px_2()
                .py_2()
                .child("No variables yet.")
                .into_any_element()
        } else {
            div().into_any_element()
        });
        variables_rows =
            variables_rows.children(self.variable_display_order.iter().copied().map(|index| {
                let variable = &self.variables[index];
                let key_input = self.variable_name_inputs[index].clone();
                let value_input = self.variable_value_inputs[index].clone();
                let key_has_selection = !key_input.read(cx).selected_range().is_empty();
                let value_has_selection = !value_input.read(cx).selected_range().is_empty();
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(cx.theme().border)
                    .child(
                        div().w(px(28.0)).child(
                            gpui_kit::component::checkbox::Checkbox::new(format!(
                                "env-var-enabled-{index}"
                            ))
                            .small()
                            .checked(variable.enabled)
                            .on_click(cx.listener(
                                move |this, checked: &bool, _, cx| {
                                    if let Some(variable) = this.variables.get_mut(index) {
                                        variable.enabled = *checked;
                                        this.schedule_variables_save(cx);
                                        cx.notify();
                                    }
                                },
                            )),
                        ),
                    )
                    .child(
                        div().w(px(180.0)).child(
                            Input::new(&key_input)
                                .small()
                                .w_full()
                                .appearance(false)
                                .context_menu({
                                    move |menu, _, cx| {
                                        build_text_edit_context_menu(
                                            menu,
                                            key_has_selection,
                                            cx.theme().muted_foreground,
                                        )
                                    }
                                }),
                        ),
                    )
                    .child(
                        div().flex_1().child(
                            Input::new(&value_input)
                                .small()
                                .w_full()
                                .appearance(false)
                                .context_menu({
                                    move |menu, _, cx| {
                                        build_text_edit_context_menu(
                                            menu,
                                            value_has_selection,
                                            cx.theme().muted_foreground,
                                        )
                                    }
                                }),
                        ),
                    )
                    .child(
                        div().w(px(28.0)).child(
                            Button::new(format!("delete-environment-variable-{index}"))
                                .small()
                                .ghost()
                                .cursor_pointer()
                                .icon(
                                    Icon::default()
                                        .path("icons/delete.svg")
                                        .size(px(14.0))
                                        .text_color(cx.theme().muted_foreground),
                                )
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.remove_variable(index, window, cx);
                                })),
                        ),
                    )
            }));
        variables_rows = variables_rows.child(
            h_flex().w_full().justify_end().pt_2().child(
                Button::new("add-environment-variable")
                    .small()
                    .cursor_pointer()
                    .label("Add variable")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.add_variable(window, cx);
                    })),
            ),
        );
        variables_panel = variables_panel.child(div().w_full().child(variables_rows));

        if !self.show_environment_selector {
            if !has_selected_environment {
                return v_flex()
                    .track_focus(&self.focus_handle)
                    .w_full()
                    .h_full()
                    .p_4()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .child(
                        v_flex()
                            .w_full()
                            .max_w(px(360.0))
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_base()
                                    .font_semibold()
                                    .child("No environment selected"),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_center()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(
                                        "Create an environment or select one to manage variables.",
                                    ),
                            ),
                    )
                    .into_any_element();
            }
            return v_flex()
                .track_focus(&self.focus_handle)
                .w_full()
                .h_full()
                .p_2()
                .child(
                    div()
                        .w_full()
                        .h_full()
                        .overflow_y_scrollbar()
                        .child(variables_panel),
                )
                .into_any_element();
        }

        v_flex()
            .track_focus(&self.focus_handle)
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
                            .w(px(260.0))
                            .h_full()
                            .rounded(px(8.0))
                            .border_1()
                            .border_color(cx.theme().border)
                            .bg(cx.theme().background)
                            .overflow_hidden()
                            .p_3()
                            .gap_2()
                            .child(
                                v_flex()
                                    .w_full()
                                    .gap_1()
                                    .child(div().text_xs().font_semibold().child("Environments")),
                            )
                            .child(v_flex().w_full().flex_1().min_h_0().child(
                                div().w_full().h_full().overflow_y_scrollbar().child(
                                    v_flex().w_full().gap_1().children(
                                        self.options.clone().into_iter().map(
                                            |(environment_id, label)| {
                                                let is_current = Some(environment_id)
                                                    == self.active_environment_id;
                                                let mut row_content = h_flex()
                                                    .w_full()
                                                    .items_center()
                                                    .justify_between()
                                                    .gap_2()
                                                    .child(
                                                        div()
                                                            .min_w_0()
                                                            .flex_1()
                                                            .text_sm()
                                                            .truncate()
                                                            .child(label),
                                                    );
                                                if is_current {
                                                    row_content = row_content.child(
                                                        Tag::success()
                                                            .small()
                                                            .outline()
                                                            .rounded_full()
                                                            .child("Current"),
                                                    );
                                                }
                                                ListItem::new(format!(
                                                    "environment-manager-select-{environment_id}"
                                                ))
                                                .w_full()
                                                .cursor_pointer()
                                                .rounded(px(8.0))
                                                .px_3()
                                                .py_2()
                                                .selected(Some(environment_id) == self.selected_id)
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.selected_id = Some(environment_id);
                                                        this.load_variables(
                                                            environment_id,
                                                            window,
                                                            cx,
                                                        );
                                                        cx.notify();
                                                    },
                                                ))
                                                .child(row_content)
                                            },
                                        ),
                                    ),
                                ),
                            ))
                            .child(
                                Button::new("environment-manager-add-environment")
                                    .small()
                                    .w_full()
                                    .cursor_pointer()
                                    .label("Add environment")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.add_environment(window, cx);
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .h_full()
                            .rounded(px(8.0))
                            .border_1()
                            .border_color(cx.theme().border)
                            .bg(cx.theme().background)
                            .p_2()
                            .child(if has_selected_environment {
                                div()
                                    .w_full()
                                    .h_full()
                                    .overflow_y_scrollbar()
                                    .child(variables_panel)
                                    .into_any_element()
                            } else {
                                v_flex()
                                    .w_full()
                                    .h_full()
                                    .items_center()
                                    .justify_center()
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Select an environment from the left pane.")
                                    .into_any_element()
                            }),
                    ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        EnvironmentManagerDialogView, remove_variable_from_display_order,
        sorted_variable_display_order,
    };
    use crate::app_shell::{AppCommand, AppShellState, DataSyncRuntime};
    use crate::models::EnvironmentVariable;
    use crate::paths::BeamPaths;
    use crate::ui::BeamView;
    use gpui_kit::component::Root;
    use gpui_kit::{AppContext as _, Entity, TestAppContext, VisualTestContext};
    use std::collections::HashMap;
    use std::sync::mpsc::{Receiver, sync_channel};
    use std::time::Duration;
    use tempfile::TempDir;
    use ulid::Ulid;

    fn variables(names: &[&str]) -> Vec<EnvironmentVariable> {
        names
            .iter()
            .enumerate()
            .map(|(index, name)| EnvironmentVariable {
                name: (*name).to_string(),
                value: format!("value-{index}"),
                enabled: index % 2 == 0,
                description: Some(format!("description-{index}")),
            })
            .collect()
    }

    fn displayed_names<'a>(variables: &'a [EnvironmentVariable], order: &[usize]) -> Vec<&'a str> {
        order
            .iter()
            .map(|&index| variables[index].name.as_str())
            .collect()
    }

    #[test]
    fn sheet_order_sorts_case_insensitively_without_changing_saved_variables() {
        let variables = variables(&["zebra", "beta", "ALPHA", "Beta", "alpha"]);
        let saved = variables.clone();
        let order = sorted_variable_display_order(&variables);

        assert_eq!(order, vec![2, 4, 1, 3, 0]);
        assert_eq!(
            displayed_names(&variables, &order),
            vec!["ALPHA", "alpha", "beta", "Beta", "zebra"]
        );
        assert_eq!(saved, variables);
    }

    #[test]
    fn sheet_order_handles_empty_and_single_variable_environments() {
        assert!(sorted_variable_display_order(&[]).is_empty());
        assert_eq!(sorted_variable_display_order(&variables(&["key"])), vec![0]);
    }

    #[test]
    fn edited_keys_keep_their_positions_until_the_sheet_reopens() {
        let mut variables = variables(&["zebra", "alpha", "beta"]);
        let order = sorted_variable_display_order(&variables);
        variables[1].name = "zzzz".to_string();
        variables[0].name = "aardvark".to_string();

        assert_eq!(
            displayed_names(&variables, &order),
            vec!["zzzz", "beta", "aardvark"]
        );
        let reopened_order = sorted_variable_display_order(&variables);
        assert_eq!(
            displayed_names(&variables, &reopened_order),
            vec!["aardvark", "beta", "zzzz"]
        );
    }

    #[test]
    fn deleting_a_sorted_row_preserves_remaining_rows_and_their_values() {
        let mut variables = variables(&["zebra", "alpha", "beta"]);
        let mut order = sorted_variable_display_order(&variables);
        let removed_index = order[0];
        variables.remove(removed_index);
        remove_variable_from_display_order(&mut order, removed_index);

        assert_eq!(displayed_names(&variables, &order), vec!["beta", "zebra"]);
        assert_eq!(variables[order[0]].value, "value-2");
        assert_eq!(variables[order[1]].value, "value-0");
        for _ in 0..2 {
            let removed_index = order[0];
            variables.remove(removed_index);
            remove_variable_from_display_order(&mut order, removed_index);
        }
        assert!(order.is_empty());
    }

    struct DialogFixture {
        dialog: Entity<EnvironmentManagerDialogView>,
        commands: Receiver<AppCommand>,
        _directory: TempDir,
    }

    fn dialog_fixture(cx: &mut TestAppContext) -> (DialogFixture, &mut VisualTestContext) {
        cx.update(gpui_kit::init);
        let directory = tempfile::tempdir().expect("fixture directory");
        let paths = BeamPaths::from_root(directory.path().to_path_buf());
        let (command_tx, commands) = sync_channel(32);
        let (_events, event_rx) = tokio::sync::mpsc::unbounded_channel();
        let beam_paths = paths.clone();
        let (root, cx) = cx.add_window_view(move |window, cx| {
            let view = cx.new(|cx| {
                BeamView::new(
                    AppShellState::default(),
                    vec![],
                    DataSyncRuntime {
                        command_tx,
                        event_rx,
                    },
                    beam_paths,
                    window,
                    cx,
                )
            });
            Root::new(view, window, cx)
        });
        let beam_view = root.read_with(cx, |root, _| {
            root.view()
                .clone()
                .downcast::<BeamView>()
                .expect("Beam view")
        });
        let environment_id = Ulid::new();
        let dialog = cx.update(|window, cx| {
            cx.new(|cx| {
                EnvironmentManagerDialogView::new(
                    beam_view,
                    paths,
                    vec![(environment_id, "Local".to_string())],
                    HashMap::new(),
                    Some(environment_id),
                    Some(environment_id),
                    window,
                    cx,
                )
            })
        });
        // No environment file exists, so give the name input a value the save accepts.
        cx.update(|window, cx| {
            let input = dialog.read(cx).environment_name_input.clone();
            input.update(cx, |input, cx| {
                input.set_value("Local".to_string(), window, cx)
            });
        });
        cx.run_until_parked();
        dialog.update(cx, |dialog, _| {
            dialog.loaded_environment_name = Some("Local".to_string());
            dialog.pending_variables_save_due_at = None;
        });
        while commands.try_recv().is_ok() {}
        (
            DialogFixture {
                dialog,
                commands,
                _directory: directory,
            },
            cx,
        )
    }

    fn schedule_save(dialog: &Entity<EnvironmentManagerDialogView>, cx: &mut VisualTestContext) {
        dialog.update(cx, |dialog, cx| dialog.schedule_variables_save(cx));
    }

    fn advance_clock_ms(cx: &mut VisualTestContext, millis: u64) {
        cx.background_executor
            .advance_clock(Duration::from_millis(millis));
        cx.run_until_parked();
    }

    /// Drains the command queue and returns a label for each command in it.
    fn queued_commands(commands: &Receiver<AppCommand>) -> Vec<&'static str> {
        let mut names = Vec::new();
        while let Ok(command) = commands.try_recv() {
            names.push(match command {
                AppCommand::UpdateEnvironmentVariables { .. } => "update",
                AppCommand::RenameEnvironment { .. } => "rename",
                AppCommand::DuplicateEnvironment { .. } => "duplicate",
                AppCommand::DeleteEnvironment { .. } => "delete",
                _ => "other",
            });
        }
        names
    }

    #[gpui_kit::test]
    fn variables_save_fires_once_after_the_delay(cx: &mut TestAppContext) {
        let (fixture, cx) = dialog_fixture(cx);

        schedule_save(&fixture.dialog, cx);
        advance_clock_ms(cx, 349);
        assert!(queued_commands(&fixture.commands).is_empty());

        advance_clock_ms(cx, 1);
        assert_eq!(queued_commands(&fixture.commands), vec!["update"]);

        advance_clock_ms(cx, 1000);
        assert!(queued_commands(&fixture.commands).is_empty());
    }

    #[gpui_kit::test]
    fn variables_save_waits_for_the_last_edit(cx: &mut TestAppContext) {
        let (fixture, cx) = dialog_fixture(cx);

        schedule_save(&fixture.dialog, cx);
        advance_clock_ms(cx, 200);
        schedule_save(&fixture.dialog, cx);
        advance_clock_ms(cx, 200);
        schedule_save(&fixture.dialog, cx);
        advance_clock_ms(cx, 349);
        assert!(queued_commands(&fixture.commands).is_empty());

        advance_clock_ms(cx, 1);
        assert_eq!(queued_commands(&fixture.commands), vec!["update"]);

        advance_clock_ms(cx, 1000);
        assert!(queued_commands(&fixture.commands).is_empty());
    }

    #[gpui_kit::test]
    fn duplicate_flushes_the_pending_save_first(cx: &mut TestAppContext) {
        let (fixture, cx) = dialog_fixture(cx);

        schedule_save(&fixture.dialog, cx);
        advance_clock_ms(cx, 100);
        fixture
            .dialog
            .update(cx, |dialog, cx| dialog.duplicate_selected_environment(cx));
        assert_eq!(
            queued_commands(&fixture.commands),
            vec!["update", "duplicate"]
        );

        advance_clock_ms(cx, 1000);
        assert!(queued_commands(&fixture.commands).is_empty());
    }

    #[gpui_kit::test]
    fn deleting_the_environment_cancels_the_pending_save(cx: &mut TestAppContext) {
        let (fixture, cx) = dialog_fixture(cx);

        schedule_save(&fixture.dialog, cx);
        advance_clock_ms(cx, 100);
        cx.update(|window, cx| {
            fixture.dialog.update(cx, |dialog, cx| {
                dialog.delete_selected_environment(window, cx)
            })
        });
        advance_clock_ms(cx, 1000);
        assert_eq!(queued_commands(&fixture.commands), vec!["delete"]);
        fixture.dialog.read_with(cx, |dialog, _| {
            assert!(!dialog.variables_save_task_scheduled);
        });
    }

    #[gpui_kit::test]
    fn dropping_the_dialog_still_saves_pending_edits(cx: &mut TestAppContext) {
        let (fixture, cx) = dialog_fixture(cx);
        let DialogFixture {
            dialog,
            commands,
            _directory,
        } = fixture;

        schedule_save(&dialog, cx);
        advance_clock_ms(cx, 100);
        drop(dialog);
        cx.update(|_, _| {});
        cx.run_until_parked();
        assert_eq!(queued_commands(&commands), vec!["update"]);

        advance_clock_ms(cx, 1000);
        assert!(queued_commands(&commands).is_empty());
    }
}
