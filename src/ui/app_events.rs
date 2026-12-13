use super::*;

impl BeamView {
    pub(in crate::ui) fn publish_app_command(&self, command: AppCommand) -> Result<(), String> {
        let operation = command.operation();
        self.app_command_tx
            .try_send(command)
            .map_err(|error| match error {
                std::sync::mpsc::TrySendError::Full(_) => format!(
                    "Backpressure: data sync queue is full for operation '{}'.",
                    operation.as_str()
                ),
                std::sync::mpsc::TrySendError::Disconnected(_) => {
                    "Failed to send command to data sync worker: worker disconnected.".to_string()
                }
            })
    }

    /// Applies worker events as they arrive. The task sleeps until the worker sends an event,
    /// and applies everything already queued in one batch so a burst costs one render.
    pub(in crate::ui) fn listen_for_app_events(
        &mut self,
        mut event_rx: tokio::sync::mpsc::UnboundedReceiver<AppEvent>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.app_event_task = cx.spawn_in(window, async move |this, cx| {
            while let Some(first_event) = event_rx.recv().await {
                let mut events = vec![first_event];
                while let Ok(event) = event_rx.try_recv() {
                    events.push(event);
                }
                let applied = this.update_in(cx, |this, window, cx| {
                    this.process_app_events(events, window, cx);
                });
                if applied.is_err() {
                    break;
                }
            }
        });
    }

    fn apply_active_workspace_ui_state(
        &mut self,
        workspace_id: Option<Ulid>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.clear_tree_drag_hover(cx);
        self.workspace_scroll_handle = workspace_id
            .map(|id| {
                self.workspace_tree_scroll_handles
                    .entry(id)
                    .or_insert_with(VirtualListScrollHandle::new)
                    .clone()
            })
            .unwrap_or_else(VirtualListScrollHandle::new);
        self.reveal_active_workspace_tab();
        self.invalidate_environment_variable_caches();
        self.dismiss_environment_variable_overlays(cx);
        self.request_view_histories
            .set_active_workspace(workspace_id);
        let data_root = DataRootPaths::default_user_config();
        if let Some(workspace_id) = workspace_id
            && let Some(entry) = self
                .shell
                .workspace
                .all_workspaces
                .iter()
                .find(|entry| entry.workspace_id == workspace_id)
        {
            self.current_workspace_paths = data_root.workspace_paths(&entry.path);
        }
        self.active_request_cache = None;
        self.graphql = Default::default();
        self.request_body_editor_cache.clear();
        self.request_body_editor_cache_order.clear();
        self.request_url_editor_cache.clear();
        self.request_url_editor_cache_order.clear();
        self.request_file_index = Self::build_request_file_index(&self.shell);
        self.prune_request_execution_states();
        self.pending_response_scroll_offset_persistence_due_at = None;
        self.sync_request_editor_from_selection(window, cx);
    }

    fn process_app_events(
        &mut self,
        events: Vec<AppEvent>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut did_apply_any = false;
        let mut should_sync_editor = false;
        let mut selected_request_to_persist = None;

        for event in events {
            self.handle_update_restart_event(&event, cx);
            did_apply_any = true;
            match &event {
                AppEvent::RequestUpserted {
                    request,
                    command_id,
                    ..
                } => {
                    if let Some(path) = request.file_path.clone() {
                        self.request_file_index
                            .insert(request.meta.request_id, path);
                    }
                    if self
                        .active_request_cache
                        .as_ref()
                        .is_some_and(|cached| cached.meta.request_id == request.meta.request_id)
                    {
                        self.active_request_cache = Some(request.clone());
                    }
                    self.shell.apply_event(&event);
                    if self.pending_request_creations.remove(command_id) {
                        if let Err(error) = self.select_request(request.meta.request_id, window, cx)
                        {
                            window.push_notification(error, cx);
                            continue;
                        }
                        self.commit_request_selection(window, cx);
                        selected_request_to_persist = Some(request.meta.request_id);
                    }
                }
                AppEvent::RequestDeleted { request_id, .. } => {
                    let deleted_selected =
                        self.shell.workspace_tree.selected_request_id() == Some(*request_id);
                    self.clear_request_execution_state(*request_id);
                    self.request_file_index.remove(request_id);
                    self.request_view_histories.prune(*request_id);
                    self.graphql.remove_request(*request_id);
                    self.request_body_editor_cache.remove(request_id);
                    self.request_body_editor_cache_order
                        .retain(|id| id != request_id);
                    self.request_url_editor_cache.remove(request_id);
                    self.request_url_editor_cache_order
                        .retain(|id| id != request_id);
                    if let Some(offsets) = self
                        .shell
                        .workspace
                        .workspace_id
                        .and_then(|id| self.workspace_response_scroll_offsets.get_mut(&id))
                    {
                        offsets.remove(request_id);
                    }
                    self.shell.apply_event(&event);
                    if deleted_selected {
                        should_sync_editor = true;
                    }
                }
                AppEvent::RequestMoved { request, .. } => {
                    if let Some(path) = request.file_path.clone() {
                        self.request_file_index
                            .insert(request.meta.request_id, path);
                    }
                    if self
                        .active_request_cache
                        .as_ref()
                        .is_some_and(|cached| cached.meta.request_id == request.meta.request_id)
                    {
                        self.active_request_cache = Some(request.clone());
                    }
                    self.shell.apply_event(&event);
                    if self.shell.workspace_tree.selected_request_id()
                        == Some(request.meta.request_id)
                    {
                        should_sync_editor = true;
                    }
                }
                AppEvent::FolderMoved { .. } => {
                    self.shell.apply_event(&event);
                    self.request_file_index = Self::build_request_file_index(&self.shell);
                    self.active_request_cache = None;
                    self.refresh_active_request_cache();
                }
                AppEvent::SyncFailed {
                    command_id,
                    operation,
                    error,
                } => {
                    self.pending_request_creations.remove(command_id);
                    self.pending_folder_placements.remove(command_id);
                    self.shell.apply_event(&event);
                    log::error!(
                        "sync_failure command_id={} operation={} error={}",
                        command_id,
                        operation.as_str(),
                        error
                    );
                    window.push_notification(error.clone(), cx);
                }
                AppEvent::EnvironmentUpserted {
                    environment,
                    command_id,
                } => {
                    self.shell.apply_event(&event);
                    if self.selected_environment_id_for_view() == Some(environment.environment_id) {
                        self.invalidate_environment_variable_caches();
                    }
                    self.refresh_environment_manager_dialog_if_open(
                        Some((environment.environment_id, command_id.clone())),
                        window,
                        cx,
                    );
                }
                AppEvent::EnvironmentDeleted { environment_id, .. } => {
                    let selected = self.selected_environment_id_for_view() == Some(*environment_id);
                    self.shell.apply_event(&event);
                    if selected {
                        self.invalidate_environment_variable_caches();
                        self.dismiss_environment_variable_overlays(cx);
                    }
                    if let Err(error) = self.persist_environment_selection_state() {
                        window.push_notification(error, cx);
                    }
                    self.refresh_environment_manager_dialog_if_open(None, window, cx);
                }
                AppEvent::FolderUpserted {
                    folder,
                    manifest_path,
                    command_id,
                } => {
                    self.shell.apply_event(&event);
                    if let Some(placement) = self.pending_folder_placements.remove(command_id) {
                        match placement {
                            PendingFolderPlacement::After {
                                parent,
                                insertion_index,
                                known_target_manifest_path,
                            } => {
                                self.perform_tree_move_action(
                                    TreeMoveAction::MoveFolder(MoveFolderInput {
                                        folder_id: folder.folder_id,
                                        new_parent: parent,
                                        insertion_index,
                                        known_folder_manifest_path: manifest_path.clone(),
                                        known_target_manifest_path,
                                    }),
                                    None,
                                    None,
                                    window,
                                    cx,
                                );
                            }
                        }
                    }
                }
                AppEvent::WorkspaceSwitched { workspace_id, .. } => {
                    self.persist_current_response_scroll_offset(cx);
                    self.shell.apply_event(&event);
                    self.apply_active_workspace_ui_state(Some(*workspace_id), window, cx);
                    self.seed_request_view_history();
                }
                AppEvent::WorkspaceDeleted {
                    workspace_id,
                    new_active_workspace_id,
                    workspace_name,
                    new_active_workspace_name,
                    ..
                } => {
                    let deleted_active = self.shell.workspace.workspace_id == Some(*workspace_id);
                    self.request_view_histories.prune_workspace(*workspace_id);
                    self.workspace_tree_scroll_handles.remove(workspace_id);
                    self.workspace_response_scroll_offsets.remove(workspace_id);
                    self.shell.apply_event(&event);
                    if deleted_active {
                        self.apply_active_workspace_ui_state(*new_active_workspace_id, window, cx);
                        self.seed_request_view_history();
                        if !new_active_workspace_name.is_empty() {
                            window.push_notification(
                                format!(
                                    "Workspace \"{workspace_name}\" deleted. Switched to \"{new_active_workspace_name}\"."
                                ),
                                cx,
                            );
                        } else {
                            window.push_notification(
                                format!("Workspace \"{workspace_name}\" deleted."),
                                cx,
                            );
                        }
                    } else {
                        window.push_notification(
                            format!("Workspace \"{workspace_name}\" deleted."),
                            cx,
                        );
                    }
                }
                AppEvent::ImportResult { result, command_id } => {
                    if let Some(ref import_dialog) = self.import_dialog_view {
                        import_dialog.update(cx, |dialog, cx| {
                            dialog.handle_import_result(result.clone(), command_id.clone(), cx);
                        });
                    }
                }
                _ => self.shell.apply_event(&event),
            }
        }

        if let Some(request_id) = selected_request_to_persist
            && let Err(error) = self.persist_last_opened_request_id(request_id)
        {
            window.push_notification(error, cx);
        }
        if should_sync_editor {
            self.sync_request_editor_from_selection(window, cx);
        }
        if did_apply_any {
            cx.notify();
        }
    }
}
