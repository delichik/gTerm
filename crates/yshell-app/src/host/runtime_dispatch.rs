//! Host-side AppRuntime method dispatch for Shell `UiCall` IPC.
//!
//! Generated from bootstrap callback surface; Host owns AppRuntime.

use serde_json::{json, Value};

use crate::runtime::AppRuntime;

use super::shell_ipc::{projection_json, WireTerminalAppearance};

/// Dispatch a named UI method against the Host-owned runtime.
pub fn dispatch(runtime: &mut AppRuntime, method: &str, args: Value) -> Result<Value, String> {
    match method {
        "projection" => Ok(projection_json(&runtime.projection())),
        "projection_for_window" => {
            let window_id = arg_u64(&args, 0)?;
            Ok(projection_json(&runtime.projection_for_window(window_id)))
        }
        "prepare_desktop_startup_projection" => {
            let _ = runtime.prepare_desktop_startup_projection();
            Ok(projection_json(&runtime.projection()))
        }
        "prepare_desktop_startup_workspace" => {
            let _ = runtime.prepare_desktop_startup_workspace();
            Ok(projection_json(&runtime.projection()))
        }
        "request_master_password_unlock" => {
            let _ = runtime.request_master_password_unlock();
            Ok(projection_json(&runtime.projection()))
        }
        "update_master_password_unlock_password" => {
            let a0 = arg_str(&args, 0)?;
            Ok(projection_json(
                &runtime.update_master_password_unlock_password(&a0),
            ))
        }
        "submit_master_password_unlock" => {
            Ok(projection_json(&runtime.submit_master_password_unlock()))
        }
        "forgot_master_password" => Ok(projection_json(&runtime.forgot_master_password())),
        "dismiss_master_password_unlock" => {
            Ok(projection_json(&runtime.dismiss_master_password_unlock()))
        }
        "cancel_auth_prompt" => Ok(projection_json(&runtime.cancel_auth_prompt())),
        "submit_auth_prompt" => Ok(projection_json(&runtime.submit_auth_prompt())),
        // Auth prompt "Remember password" checkbox (GPUI auth dialog emits
        // this with the exact new boolean on click / Enter / Space). Runtime
        // method existed since N4 but was not reachable over shell IPC.
        "toggle_auth_prompt_remember_password" => {
            let checked = arg_bool(&args, 0)?;
            Ok(projection_json(
                &runtime.toggle_auth_prompt_remember_password(checked),
            ))
        }
        "register_window" => {
            let window_id = arg_u64(&args, 0)?;
            runtime.register_window(window_id);
            Ok(Value::Null)
        }
        "allocate_window" => {
            // Host-authoritative window id allocation for second-launch windows:
            // the new window starts with a fresh New Tab page (otherwise the
            // Shell would immediately close the empty secondary window).
            let window_id = runtime.allocate_window_id();
            runtime.register_window(window_id);
            runtime.focus_window(window_id);
            let _ = runtime.open_new_tab();
            Ok(json!(window_id))
        }
        "focus_window" => {
            let window_id = arg_u64(&args, 0)?;
            runtime.focus_window(window_id);
            Ok(Value::Null)
        }
        "close_window_tabs" => {
            let window_id = arg_u64(&args, 0)?;
            runtime.close_window_tabs(window_id);
            Ok(Value::Null)
        }
        "note_ui_scale_factor" => {
            let scale = arg_f32(&args, 0)?;
            runtime.note_ui_scale_factor(scale);
            Ok(Value::Null)
        }
        "take_ui_dirty" => Ok(Value::Bool(runtime.take_ui_dirty())),
        "mark_ui_dirty" => {
            runtime.mark_ui_dirty();
            Ok(Value::Null)
        }
        "mcp_enabled" => Ok(Value::Bool(runtime.mcp_enabled())),
        "ui_language" => Ok(Value::String(runtime.ui_language().to_owned())),
        "main_window_id" => Ok(match runtime.main_window_id() {
            Some(id) => json!(id),
            None => Value::Null,
        }),
        "window_of_tab" => {
            let tab_id = arg_str(&args, 0)?;
            Ok(match runtime.window_of_tab(&tab_id) {
                Some(id) => json!(id),
                None => Value::Null,
            })
        }
        "move_tab_to_window" => {
            let tab_id = arg_str(&args, 0)?;
            let window_id = arg_u64(&args, 1)?;
            runtime
                .move_tab_to_window(&tab_id, window_id)
                .map(|_| Value::Null)
                .map_err(|e| e.to_string())
        }
        // D38：Host 是窗口 id 的唯一分配者。Shell 请求 "移动到新窗口" 时由 Host
        // 分配稳定 id、登记窗口并把标签迁过去；Shell 再为返回的 id 创建 Slint 窗口。
        "move_tab_to_new_window" => {
            let tab_id = arg_str(&args, 0)?;
            let window_id = runtime.allocate_window_id();
            runtime.register_window(window_id);
            match runtime.move_tab_to_window(&tab_id, window_id) {
                Ok(()) => Ok(json!({ "window_id": window_id })),
                Err(error) => {
                    // 回滚：不留一个没有任何标签的幽灵窗口。
                    runtime.close_window_tabs(window_id);
                    Err(error.to_string())
                }
            }
        }
        "window_tab_ids" => {
            let window_id = arg_u64(&args, 0)?;
            Ok(json!(runtime.window_tab_ids(window_id)))
        }
        "stop_all_session_logging" => {
            runtime.stop_all_session_logging();
            Ok(Value::Null)
        }
        "poll_all_terminal_outputs" => match runtime.poll_all_terminal_outputs() {
            Ok(Some(p)) => Ok(json!({ "dirty": true, "projection": projection_json(&p) })),
            Ok(None) => Ok(json!({ "dirty": false })),
            Err(e) => Err(e.to_string()),
        },
        "auto_copy_terminal_selection" => Ok(match runtime.auto_copy_terminal_selection() {
            Some(text) => Value::String(text),
            None => Value::Null,
        }),
        "confirm_close_tabs_with" => {
            let dont_ask = arg_bool(&args, 0)?;
            runtime
                .confirm_close_tabs_with(dont_ask)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "reconnect_tab_session" => {
            let tab_id = arg_str(&args, 0)?;
            runtime
                .reconnect_tab_session(&tab_id)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "disconnect_tab_session" => {
            let tab_id = arg_str(&args, 0)?;
            runtime
                .disconnect_tab_session(&tab_id)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "activate_sftp_entry" => runtime
            .activate_sftp_entry()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "activate_sftp_row" => {
            let a0 = arg_i32(&args, 0)?;
            runtime
                .activate_sftp_row(a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "activate_tab" => {
            let a0 = arg_str(&args, 0)?;
            runtime
                .activate_tab(&a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "add_editor_tunnel_forward" => runtime
            .add_editor_tunnel_forward()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "cancel_close_tabs" => Ok(projection_json(&runtime.cancel_close_tabs())),
        "cancel_connection_overlay" => runtime
            .cancel_connection_overlay()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "cancel_discard_session_editor" => {
            Ok(projection_json(&runtime.cancel_discard_session_editor()))
        }
        "cancel_host_key_prompt" => Ok(projection_json(&runtime.cancel_host_key_prompt())),
        "cancel_password_prompt" => Ok(projection_json(&runtime.cancel_password_prompt())),
        "cancel_sftp_remote_edit" => runtime
            .cancel_sftp_remote_edit()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "clear_active_terminal" => runtime
            .clear_active_terminal()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "clear_active_terminal_scrollback" => runtime
            .clear_active_terminal_scrollback()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "clear_editor_tunnels" => Ok(projection_json(&runtime.clear_editor_tunnels())),
        "clear_saved_selection" => Ok(projection_json(&runtime.clear_saved_selection())),
        "close_logging_dialog" => Ok(projection_json(&runtime.close_logging_dialog())),
        "close_split_pane" => {
            let pane = arg_list(&args)?
                .first()
                .and_then(|v| v.as_i64())
                .and_then(|i| i32::try_from(i).ok());
            runtime
                .close_split_pane(pane)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "confirm_discard_session_editor" => {
            Ok(projection_json(&runtime.confirm_discard_session_editor()))
        }
        "copy_active_terminal_current_line" => runtime
            .copy_active_terminal_current_line()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "copy_active_terminal_visible_text" => runtime
            .copy_active_terminal_visible_text()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "create_folder_under_editor_target" => runtime
            .create_folder_under_editor_target()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "delete_selected_saved_session" => runtime
            .delete_selected_saved_session()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "delete_sftp_selected" => runtime
            .delete_sftp_selected()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "disconnect_active_session" => runtime
            .disconnect_active_session()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "dismiss_quick_connect" => Ok(projection_json(&runtime.dismiss_quick_connect())),
        "close_quick_connect" => Ok(projection_json(&runtime.close_quick_connect())),
        "open_new_tab" => Ok(projection_json(&runtime.open_new_tab())),
        "duplicate_selected_saved_session" => runtime
            .duplicate_selected_saved_session()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "duplicate_tab" => {
            let a0 = arg_str(&args, 0)?;
            runtime
                .duplicate_tab(&a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "edit_sftp_selected" => runtime
            .edit_sftp_selected()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "exit_mcp_control" => Ok(projection_json(&runtime.exit_mcp_control())),
        "finish_active_terminal_selection" => runtime
            .finish_active_terminal_selection()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "focus_split_pane" => {
            let a0 = arg_i32(&args, 0)?;
            runtime
                .focus_split_pane(a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "handle_new_session" => Ok(projection_json(&runtime.handle_new_session())),
        "handle_new_tab_default" => Ok(projection_json(&runtime.handle_new_tab_default())),
        "handle_quick_connect" => {
            let a0 = arg_str(&args, 0)?;
            runtime
                .handle_quick_connect(&a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "open_first_saved_session" => runtime
            .open_first_saved_session()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        // Local terminal tabs use the Host's real local PTY runtime
        // (`yshell-local` -> default platform shell -> SessionRuntime), never a
        // Shell-side fake PTY or a bypass of the Host session pipeline. The
        // GPUI File menu / Ctrl+Shift+T / New Tab welcome button route here.
        "open_local_terminal" => Ok(projection_json(&runtime.open_local_terminal())),
        "open_proxies_manager" => Ok(projection_json(&runtime.open_proxies_manager())),
        "open_quick_connect" => Ok(projection_json(&runtime.open_quick_connect())),
        "open_selected_saved_session" => runtime
            .open_selected_saved_session()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "open_selected_saved_session_sftp" => runtime
            .open_selected_saved_session_sftp()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "open_sftp_crumb" => {
            let a0 = arg_i32(&args, 0)?;
            runtime
                .open_sftp_crumb(a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "open_sftp_parent" => runtime
            .open_sftp_parent()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "open_sftp_path" => {
            let a0 = arg_str(&args, 0)?;
            runtime
                .open_sftp_path(&a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "place_tab_split" => {
            let tab_id = arg_str(&args, 0)?;
            let pane = arg_u64(&args, 1)?;
            let direction = arg_str(&args, 2)?;
            runtime
                .place_tab_split(&tab_id, pane, &direction)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "quick_connect_history_clear" => runtime
            .quick_connect_history_clear()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        // --- Quick Connect protocol form + connection toolbar -----------------
        "set_quick_connect_protocol" => {
            let a0 = arg_str(&args, 0)?;
            Ok(projection_json(&runtime.set_quick_connect_protocol(&a0)))
        }
        "update_quick_connect_field" => {
            let a0 = arg_str(&args, 0)?;
            let a1 = arg_str(&args, 1)?;
            Ok(projection_json(
                &runtime.update_quick_connect_field(&a0, &a1),
            ))
        }
        "refresh_quick_connect_serial_ports" => Ok(projection_json(
            &runtime.refresh_quick_connect_serial_ports(),
        )),
        "submit_quick_connect_form" => runtime
            .submit_quick_connect_form()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "save_quick_connect_as_session" => {
            Ok(projection_json(&runtime.save_quick_connect_as_session()))
        }
        "save_active_connection_as_session" => Ok(projection_json(
            &runtime.save_active_connection_as_session(),
        )),
        "set_active_connection_encoding" => {
            let a0 = arg_str(&args, 0)?;
            runtime
                .set_active_connection_encoding(&a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "set_new_page_quick_connect" => {
            let a0 = arg_bool(&args, 0)?;
            runtime
                .set_new_page_quick_connect(a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "serial_set_dtr" => {
            let a0 = arg_bool(&args, 0)?;
            Ok(projection_json(&runtime.serial_set_dtr(a0)))
        }
        "serial_set_rts" => {
            let a0 = arg_bool(&args, 0)?;
            Ok(projection_json(&runtime.serial_set_rts(a0)))
        }
        "serial_send_break" => Ok(projection_json(&runtime.serial_send_break())),
        "serial_hex_toggle" => Ok(projection_json(&runtime.serial_hex_toggle())),
        "serial_hex_clear" => Ok(projection_json(&runtime.serial_hex_clear())),
        "serial_hex_send" => {
            let a0 = arg_str(&args, 0)?;
            Ok(projection_json(&runtime.serial_hex_send(&a0)))
        }
        "serial_set_hex_send_newline" => {
            let a0 = arg_str(&args, 0)?;
            Ok(projection_json(&runtime.serial_set_hex_send_newline(&a0)))
        }
        // --- Quick Commands (Host-persisted rows + dialog state) -------------
        "open_quick_command_editor" => Ok(projection_json(&runtime.open_quick_command_editor())),
        "edit_quick_command" => {
            let id = arg_str(&args, 0)?;
            Ok(projection_json(&runtime.edit_quick_command(&id)))
        }
        "duplicate_quick_command" => {
            let id = arg_str(&args, 0)?;
            Ok(projection_json(&runtime.duplicate_quick_command(&id)))
        }
        "update_quick_command_editor_field" => {
            let field = arg_str(&args, 0)?;
            let value = arg_str(&args, 1)?;
            Ok(projection_json(
                &runtime.update_quick_command_editor_field(&field, &value),
            ))
        }
        "quick_command_editor_cancel" => {
            Ok(projection_json(&runtime.quick_command_editor_cancel()))
        }
        "save_quick_command" => {
            let id = arg_str(&args, 0)?;
            let label = arg_str(&args, 1)?;
            let command = arg_str(&args, 2)?;
            Ok(projection_json(
                &runtime.save_quick_command(&id, &label, &command),
            ))
        }
        "quick_command_request_delete" => {
            let id = arg_str(&args, 0)?;
            Ok(projection_json(&runtime.quick_command_request_delete(&id)))
        }
        "quick_command_cancel_delete" => {
            Ok(projection_json(&runtime.quick_command_cancel_delete()))
        }
        "quick_command_confirm_delete" => {
            Ok(projection_json(&runtime.quick_command_confirm_delete()))
        }
        "move_quick_command" => {
            let id = arg_str(&args, 0)?;
            let delta = arg_i32(&args, 1)?;
            Ok(projection_json(&runtime.move_quick_command(&id, delta)))
        }
        "run_quick_command" => {
            let id = arg_str(&args, 0)?;
            Ok(projection_json(&runtime.run_quick_command(&id)))
        }
        // --- Quick Command groups (Host-persisted groups + dialogs) ----------
        "open_quick_command_editor_in_group" => {
            let group_id = arg_str(&args, 0)?;
            Ok(projection_json(
                &runtime.open_quick_command_editor_in_group(&group_id),
            ))
        }
        "open_quick_command_group_editor" => {
            Ok(projection_json(&runtime.open_quick_command_group_editor()))
        }
        "edit_quick_command_group" => {
            let id = arg_str(&args, 0)?;
            Ok(projection_json(&runtime.edit_quick_command_group(&id)))
        }
        "update_quick_command_group_editor_field" => {
            let field = arg_str(&args, 0)?;
            let value = arg_str(&args, 1)?;
            Ok(projection_json(
                &runtime.update_quick_command_group_editor_field(&field, &value),
            ))
        }
        "quick_command_group_editor_cancel" => Ok(projection_json(
            &runtime.quick_command_group_editor_cancel(),
        )),
        "save_quick_command_group" => {
            let id = arg_str(&args, 0)?;
            let name = arg_str(&args, 1)?;
            Ok(projection_json(
                &runtime.save_quick_command_group(&id, &name),
            ))
        }
        "move_quick_command_group" => {
            let id = arg_str(&args, 0)?;
            let delta = arg_i32(&args, 1)?;
            Ok(projection_json(
                &runtime.move_quick_command_group(&id, delta),
            ))
        }
        "quick_command_group_request_delete" => {
            let id = arg_str(&args, 0)?;
            Ok(projection_json(
                &runtime.quick_command_group_request_delete(&id),
            ))
        }
        "quick_command_group_cancel_delete" => Ok(projection_json(
            &runtime.quick_command_group_cancel_delete(),
        )),
        "quick_command_group_confirm_delete" => Ok(projection_json(
            &runtime.quick_command_group_confirm_delete(),
        )),
        "open_quick_command_move_picker" => {
            let command_id = arg_str(&args, 0)?;
            Ok(projection_json(
                &runtime.open_quick_command_move_picker(&command_id),
            ))
        }
        "quick_command_move_confirm" => {
            let group_id = arg_str(&args, 0)?;
            Ok(projection_json(
                &runtime.quick_command_confirm_move(&group_id),
            ))
        }
        "quick_command_move_cancel" => Ok(projection_json(&runtime.quick_command_move_cancel())),
        "move_quick_command_to_group" => {
            let command_id = arg_str(&args, 0)?;
            let group_id = arg_str(&args, 1)?;
            Ok(projection_json(
                &runtime.quick_command_move_to_group(&command_id, &group_id),
            ))
        }
        "reconnect_active_session" => runtime
            .reconnect_active_session()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "refresh_active_sftp_listing" => runtime
            .refresh_active_sftp_listing()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "refresh_saved_sessions" => runtime
            .refresh_saved_sessions()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "request_close_tab" => {
            let a0 = arg_str(&args, 0)?;
            runtime
                .request_close_tab(&a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "request_close_tabs" => {
            let a0 = arg_str(&args, 0)?;
            runtime
                .request_close_tabs(&a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "reset_settings_terminal_defaults" => {
            Ok(projection_json(&runtime.reset_settings_terminal_defaults()))
        }
        "retry_connection_overlay" => runtime
            .retry_connection_overlay()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "save_active_session" => runtime
            .save_active_session()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "save_editor_and_connect" => runtime
            .save_editor_and_connect()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "save_editor_to_saved_session" => runtime
            .save_editor_to_saved_session()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "save_global_logging_settings" => runtime
            .save_global_logging_settings()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "save_settings_sftp" => runtime
            .save_settings_sftp()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "save_settings_terminal" => runtime
            .save_settings_terminal()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "save_sftp_remote_edit" => runtime
            .save_sftp_remote_edit()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "scroll_active_terminal" => {
            let a0 = arg_i32(&args, 0)?;
            runtime
                .scroll_active_terminal(a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "scroll_active_terminal_to_bottom" => runtime
            .scroll_active_terminal_to_bottom()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "select_all_active_terminal" => runtime
            .select_all_active_terminal()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "select_editor_key" => {
            let a0 = arg_i32(&args, 0)?;
            Ok(projection_json(&runtime.select_editor_key(a0)))
        }
        "select_editor_proxy" => {
            let a0 = arg_i32(&args, 0)?;
            Ok(projection_json(&runtime.select_editor_proxy(a0)))
        }
        "select_next_editor_folder" => Ok(projection_json(&runtime.select_next_editor_folder())),
        "select_next_saved_session" => Ok(projection_json(&runtime.select_next_saved_session())),
        "select_next_terminal_match" => runtime
            .select_next_terminal_match()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "select_previous_editor_folder" => {
            Ok(projection_json(&runtime.select_previous_editor_folder()))
        }
        "select_previous_saved_session" => {
            Ok(projection_json(&runtime.select_previous_saved_session()))
        }
        "select_previous_terminal_match" => runtime
            .select_previous_terminal_match()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "select_screen_active_terminal" => runtime
            .select_screen_active_terminal()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "select_session_editor_advanced" => {
            Ok(projection_json(&runtime.select_session_editor_advanced()))
        }
        "select_session_editor_appearance" => {
            Ok(projection_json(&runtime.select_session_editor_appearance()))
        }
        "select_session_editor_connection" => {
            Ok(projection_json(&runtime.select_session_editor_connection()))
        }
        "select_session_editor_general" => {
            Ok(projection_json(&runtime.select_session_editor_general()))
        }
        "select_session_editor_logging" => {
            Ok(projection_json(&runtime.select_session_editor_logging()))
        }
        "select_session_editor_proxy" => {
            Ok(projection_json(&runtime.select_session_editor_proxy()))
        }
        "select_session_editor_sftp" => Ok(projection_json(&runtime.select_session_editor_sftp())),
        "select_session_editor_terminal" => {
            Ok(projection_json(&runtime.select_session_editor_terminal()))
        }
        "select_session_editor_tunnels" => {
            Ok(projection_json(&runtime.select_session_editor_tunnels()))
        }
        "select_sftp_entry" => {
            let a0 = arg_i32(&args, 0)?;
            Ok(projection_json(&runtime.select_sftp_entry(a0)))
        }
        "send_active_terminal_input" => {
            let a0 = arg_str(&args, 0)?;
            runtime
                .send_active_terminal_input(&a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "set_confirm_close_session" => {
            let a0 = arg_bool(&args, 0)?;
            runtime
                .set_confirm_close_session(a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "set_confirm_quit_app" => {
            let a0 = arg_bool(&args, 0)?;
            runtime
                .set_confirm_quit_app(a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "set_debug_logging" => {
            let a0 = arg_bool(&args, 0)?;
            runtime
                .set_debug_logging(a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "set_editor_auth_method_agent" => {
            Ok(projection_json(&runtime.set_editor_auth_method_agent()))
        }
        "set_editor_auth_method_password" => {
            Ok(projection_json(&runtime.set_editor_auth_method_password()))
        }
        "set_editor_inherit_connection" => {
            let a0 = arg_bool(&args, 0)?;
            Ok(projection_json(&runtime.set_editor_inherit_connection(a0)))
        }
        "set_editor_proxy_mode_none" => Ok(projection_json(&runtime.set_editor_proxy_mode_none())),
        "set_editor_tunnel_kind_dynamic" => {
            Ok(projection_json(&runtime.set_editor_tunnel_kind_dynamic()))
        }
        "set_editor_tunnel_kind_local" => {
            Ok(projection_json(&runtime.set_editor_tunnel_kind_local()))
        }
        "set_editor_tunnel_kind_remote" => {
            Ok(projection_json(&runtime.set_editor_tunnel_kind_remote()))
        }
        "set_global_logging_format_raw" => {
            Ok(projection_json(&runtime.set_global_logging_format_raw()))
        }
        "set_logging_dialog_options" => Ok(projection_json(&runtime.set_logging_dialog_options(
            arg_bool(&args, 0)?,
            arg_bool(&args, 1)?,
            arg_bool(&args, 2)?,
            arg_bool(&args, 3)?,
            arg_bool(&args, 4)?,
        ))),
        "set_logging_dialog_path_error" => {
            let a0 = arg_str(&args, 0)?;
            Ok(projection_json(&runtime.set_logging_dialog_path_error(&a0)))
        }
        "set_mcp_enabled" => {
            let a0 = arg_bool(&args, 0)?;
            runtime
                .set_mcp_enabled(a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "set_resident_in_tray" => {
            let a0 = arg_bool(&args, 0)?;
            runtime
                .set_resident_in_tray(a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "update_mcp_port" => {
            let a0 = arg_str(&args, 0)?;
            let port = a0
                .parse::<u16>()
                .map_err(|_| format!("invalid MCP port `{a0}`"))?;
            runtime
                .set_mcp_port(port)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "update_mcp_control_grant_minutes" => {
            let a0 = arg_str(&args, 0)?;
            let minutes = a0
                .parse::<u32>()
                .map_err(|_| format!("invalid MCP control grant minutes `{a0}`"))?;
            runtime
                .update_mcp_control_grant_minutes(minutes)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "update_mcp_consent_timeout_secs" => {
            let a0 = arg_str(&args, 0)?;
            let seconds = a0
                .parse::<u32>()
                .map_err(|_| format!("invalid MCP consent timeout seconds `{a0}`"))?;
            runtime
                .update_mcp_consent_timeout_secs(seconds)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "set_mcp_consent_timeout_allow" => {
            let a0 = arg_bool(&args, 0)?;
            runtime
                .set_mcp_consent_timeout_allow(a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "set_mcp_listen_lan" => {
            let lan = arg_bool(&args, 0)?;
            let mode = if lan {
                yshell_config::McpListenMode::Lan
            } else {
                yshell_config::McpListenMode::Local
            };
            runtime
                .set_mcp_listen_mode(mode)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "update_mcp_api_key" => {
            let a0 = arg_str(&args, 0)?;
            runtime
                .set_mcp_api_key(&a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "generate_mcp_api_key" => runtime
            .generate_mcp_api_key()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "set_mcp_view_user_connections" => {
            let a0 = arg_bool(&args, 0)?;
            runtime
                .set_mcp_view_user_connections(a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "set_mcp_control_user_connections" => {
            let a0 = arg_bool(&args, 0)?;
            runtime
                .set_mcp_control_user_connections(a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "set_mcp_auto_approve_control" => {
            let a0 = arg_bool(&args, 0)?;
            runtime
                .set_mcp_auto_approve_control(a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "set_private_keys_status_feedback" => {
            let kind = arg_str(&args, 0)?;
            let text = arg_str(&args, 1)?;
            let p1 = arg_str(&args, 2)?;
            let p2 = arg_str(&args, 3)?;
            Ok(projection_json(
                &runtime.set_private_keys_status_feedback(&kind, text, p1, p2),
            ))
        }
        "set_split_ratio" => {
            let split_id = arg_i32(&args, 0)?;
            let ratio = arg_f32(&args, 1)?;
            runtime
                .set_split_ratio(split_id, ratio)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "set_terminal_search_across" => {
            let a0 = arg_bool(&args, 0)?;
            runtime
                .set_terminal_search_across(a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "set_terminal_search_regex" => {
            let a0 = arg_bool(&args, 0)?;
            runtime
                .set_terminal_search_regex(a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "set_terminal_search_case_sensitive" => {
            let a0 = arg_bool(&args, 0)?;
            runtime
                .set_terminal_search_case_sensitive(a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "set_terminal_search_whole_word" => {
            let a0 = arg_bool(&args, 0)?;
            runtime
                .set_terminal_search_whole_word(a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "set_ui_language" => {
            let a0 = arg_str(&args, 0)?;
            runtime
                .set_ui_language(&a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "sort_sftp_by" => {
            let a0 = arg_str(&args, 0)?;
            Ok(projection_json(&runtime.sort_sftp_by(&a0)))
        }
        "split_workspace" => {
            let a0 = arg_str(&args, 0)?;
            runtime
                .split_workspace(&a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "start_logging_from_dialog" => runtime
            .start_logging_from_dialog()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "start_new_saved_session_editor" => {
            Ok(projection_json(&runtime.start_new_saved_session_editor()))
        }
        "stop_input_sync_command" => Ok(projection_json(&runtime.stop_input_sync_command())),
        "stop_logging_from_dialog" => runtime
            .stop_logging_from_dialog()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "submit_password" => {
            let a0 = arg_str(&args, 0)?;
            runtime
                .submit_password(&a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "terminal_logging_start" => Ok(projection_json(&runtime.terminal_logging_start())),
        "terminal_logging_stop" => runtime
            .terminal_logging_stop()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "test_editor_auth" => Ok(projection_json(&runtime.test_editor_auth())),
        "toggle_commands" => Ok(projection_json(&runtime.toggle_commands())),
        "toggle_global_logging_enabled" => {
            Ok(projection_json(&runtime.toggle_global_logging_enabled()))
        }
        "toggle_quick_connect" => Ok(projection_json(&runtime.toggle_quick_connect())),
        "toggle_saved_folder" => {
            let a0 = arg_str(&args, 0)?;
            runtime
                .toggle_saved_folder(&a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "rename_saved_folder" => {
            let id = arg_str(&args, 0)?;
            let name = arg_str(&args, 1)?;
            runtime
                .rename_saved_folder(&id, &name)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "delete_saved_folder" => {
            let id = arg_str(&args, 0)?;
            runtime
                .delete_saved_folder(&id)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "move_saved_session_to_folder" => {
            let session_id = arg_str(&args, 0)?;
            let folder_id = arg_optional_str(&args, 1)?;
            runtime
                .move_saved_session_to_folder(&session_id, folder_id.as_deref())
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "expand_all_saved_folders" => Ok(projection_json(&runtime.expand_all_saved_folders())),
        "collapse_all_saved_folders" => Ok(projection_json(&runtime.collapse_all_saved_folders())),
        "toggle_sftp" => Ok(projection_json(&runtime.toggle_sftp())),
        "toggle_sftp_hidden_files" => Ok(projection_json(&runtime.toggle_sftp_hidden_files())),
        "toggle_tunnels" => Ok(projection_json(&runtime.toggle_tunnels())),
        "trust_host_key_and_save" => runtime
            .trust_host_key_and_save()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "trust_host_key_once" => runtime
            .trust_host_key_once()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "update_editor_host" => {
            let a0 = arg_str(&args, 0)?;
            Ok(projection_json(&runtime.update_editor_host(&a0)))
        }
        "update_editor_name" => {
            let a0 = arg_str(&args, 0)?;
            Ok(projection_json(&runtime.update_editor_name(&a0)))
        }
        "update_editor_port" => {
            let a0 = arg_str(&args, 0)?;
            Ok(projection_json(&runtime.update_editor_port(&a0)))
        }
        // --- Session editor protocol model (SSH / Telnet / serial) ------------
        "set_editor_session_type_id" => {
            let a0 = arg_str(&args, 0)?;
            runtime
                .set_editor_session_type_id(&a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "select_editor_session_type_index" => {
            let a0 = arg_i32(&args, 0)?;
            runtime
                .select_editor_session_type_index(a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "set_editor_encoding_id" => {
            let a0 = arg_str(&args, 0)?;
            runtime
                .set_editor_encoding_id(&a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "select_editor_encoding_index" => {
            let a0 = arg_i32(&args, 0)?;
            Ok(projection_json(&runtime.select_editor_encoding_index(a0)))
        }
        "update_editor_telnet_host" => {
            let a0 = arg_str(&args, 0)?;
            Ok(projection_json(&runtime.update_editor_telnet_host(&a0)))
        }
        "update_editor_telnet_port" => {
            let a0 = arg_str(&args, 0)?;
            Ok(projection_json(&runtime.update_editor_telnet_port(&a0)))
        }
        "set_editor_telnet_local_echo_id" => {
            let a0 = arg_str(&args, 0)?;
            runtime
                .set_editor_telnet_local_echo_id(&a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "select_editor_telnet_local_echo_index" => {
            let a0 = arg_i32(&args, 0)?;
            Ok(projection_json(
                &runtime.select_editor_telnet_local_echo_index(a0),
            ))
        }
        "update_editor_serial_port" => {
            let a0 = arg_str(&args, 0)?;
            Ok(projection_json(&runtime.update_editor_serial_port(&a0)))
        }
        "update_editor_serial_baud_rate" => {
            let a0 = arg_str(&args, 0)?;
            runtime
                .update_editor_serial_baud_rate(&a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "update_editor_serial_data_bits" => {
            let a0 = arg_str(&args, 0)?;
            runtime
                .update_editor_serial_data_bits(&a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "set_editor_serial_parity_id" => {
            let a0 = arg_str(&args, 0)?;
            runtime
                .set_editor_serial_parity_id(&a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "select_editor_serial_parity_index" => {
            let a0 = arg_i32(&args, 0)?;
            Ok(projection_json(
                &runtime.select_editor_serial_parity_index(a0),
            ))
        }
        "set_editor_serial_stop_bits_id" => {
            let a0 = arg_str(&args, 0)?;
            runtime
                .set_editor_serial_stop_bits_id(&a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "select_editor_serial_stop_bits_index" => {
            let a0 = arg_i32(&args, 0)?;
            Ok(projection_json(
                &runtime.select_editor_serial_stop_bits_index(a0),
            ))
        }
        "set_editor_serial_flow_control_id" => {
            let a0 = arg_str(&args, 0)?;
            runtime
                .set_editor_serial_flow_control_id(&a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "select_editor_serial_flow_control_index" => {
            let a0 = arg_i32(&args, 0)?;
            Ok(projection_json(
                &runtime.select_editor_serial_flow_control_index(a0),
            ))
        }
        "set_editor_serial_newline_id" => {
            let a0 = arg_str(&args, 0)?;
            runtime
                .set_editor_serial_newline_id(&a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "select_editor_serial_newline_index" => {
            let a0 = arg_i32(&args, 0)?;
            Ok(projection_json(
                &runtime.select_editor_serial_newline_index(a0),
            ))
        }
        "set_editor_serial_hex_send_newline_id" => {
            let a0 = arg_str(&args, 0)?;
            runtime
                .set_editor_serial_hex_send_newline_id(&a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "select_editor_serial_hex_send_newline_index" => {
            let a0 = arg_i32(&args, 0)?;
            Ok(projection_json(
                &runtime.select_editor_serial_hex_send_newline_index(a0),
            ))
        }
        "set_editor_serial_local_echo" => {
            let a0 = arg_bool(&args, 0)?;
            Ok(projection_json(&runtime.set_editor_serial_local_echo(a0)))
        }
        "set_editor_serial_dtr" => {
            let a0 = arg_bool(&args, 0)?;
            Ok(projection_json(&runtime.set_editor_serial_dtr(a0)))
        }
        "set_editor_serial_rts" => {
            let a0 = arg_bool(&args, 0)?;
            Ok(projection_json(&runtime.set_editor_serial_rts(a0)))
        }
        "set_editor_serial_hex_display" => {
            let a0 = arg_bool(&args, 0)?;
            Ok(projection_json(&runtime.set_editor_serial_hex_display(a0)))
        }
        "set_editor_ssh_algorithm_enabled" => {
            let category = arg_str(&args, 0)?;
            let name = arg_str(&args, 1)?;
            let enabled = arg_bool(&args, 2)?;
            runtime
                .set_editor_ssh_algorithm_enabled(&category, &name, enabled)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "move_editor_ssh_algorithm_up" => {
            let category = arg_str(&args, 0)?;
            let name = arg_str(&args, 1)?;
            Ok(projection_json(
                &runtime.move_editor_ssh_algorithm_up(&category, &name),
            ))
        }
        "move_editor_ssh_algorithm_down" => {
            let category = arg_str(&args, 0)?;
            let name = arg_str(&args, 1)?;
            Ok(projection_json(
                &runtime.move_editor_ssh_algorithm_down(&category, &name),
            ))
        }
        "update_quick_connect_input" => {
            let a0 = arg_str(&args, 0)?;
            Ok(projection_json(&runtime.update_quick_connect_input(&a0)))
        }
        "open_settings_appearance" => Ok(projection_json(&runtime.open_settings_appearance())),
        "close_settings_appearance" => Ok(projection_json(&runtime.close_settings_appearance())),
        "open_private_keys_manager" => Ok(projection_json(&runtime.open_private_keys_manager())),
        "close_private_keys_manager" => Ok(projection_json(&runtime.close_private_keys_manager())),
        "close_proxies_manager" => Ok(projection_json(&runtime.close_proxies_manager())),
        "open_theme_manager" => Ok(projection_json(&runtime.open_theme_manager())),
        "close_theme_manager" => Ok(projection_json(&runtime.close_theme_manager())),
        "open_host_keys_manager" => Ok(projection_json(&runtime.open_host_keys_manager())),
        "close_host_keys_manager" => Ok(projection_json(&runtime.close_host_keys_manager())),
        "open_logging_dialog" => Ok(projection_json(&runtime.open_logging_dialog())),
        "open_settings_terminal_styles_manager" => Ok(projection_json(
            &runtime.open_settings_terminal_styles_manager(),
        )),
        "save_settings_appearance" => runtime
            .save_settings_appearance()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "save_settings_all" => runtime
            .save_settings_all()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "update_settings_appearance_mode" => {
            let a0 = arg_i32(&args, 0)?;
            Ok(projection_json(
                &runtime.update_settings_appearance_mode(a0),
            ))
        }
        "update_settings_appearance_accent" => {
            let a0 = arg_i32(&args, 0)?;
            Ok(projection_json(
                &runtime.update_settings_appearance_accent(a0),
            ))
        }
        "select_settings_appearance_style" => {
            let a0 = arg_i32(&args, 0)?;
            Ok(projection_json(
                &runtime.select_settings_appearance_style(a0),
            ))
        }
        "update_settings_terminal_middle_click" => {
            let a0 = arg_i32(&args, 0)?;
            Ok(projection_json(
                &runtime.update_settings_terminal_middle_click(a0),
            ))
        }
        "update_settings_terminal_right_click" => {
            let a0 = arg_i32(&args, 0)?;
            Ok(projection_json(
                &runtime.update_settings_terminal_right_click(a0),
            ))
        }
        "update_settings_terminal_multi_line_paste" => {
            let a0 = arg_i32(&args, 0)?;
            Ok(projection_json(
                &runtime.update_settings_terminal_multi_line_paste(a0),
            ))
        }
        "update_settings_terminal_auto_copy" => {
            let a0 = arg_bool(&args, 0)?;
            Ok(projection_json(
                &runtime.update_settings_terminal_auto_copy(a0),
            ))
        }
        "update_settings_terminal_wide_line_mode" => {
            let a0 = arg_i32(&args, 0)?;
            Ok(projection_json(
                &runtime.update_settings_terminal_wide_line_mode(a0),
            ))
        }
        "update_settings_scrollback_lines" => {
            let a0 = arg_str(&args, 0)?;
            Ok(projection_json(
                &runtime.update_settings_scrollback_lines(&a0),
            ))
        }
        "update_settings_scrollback_max_cells" => {
            let a0 = arg_str(&args, 0)?;
            Ok(projection_json(
                &runtime.update_settings_scrollback_max_cells(&a0),
            ))
        }
        "update_settings_sftp_show_hidden" => {
            let a0 = arg_bool(&args, 0)?;
            Ok(projection_json(
                &runtime.update_settings_sftp_show_hidden(a0),
            ))
        }
        "update_settings_sftp_show_local_directory" => {
            let a0 = arg_bool(&args, 0)?;
            Ok(projection_json(
                &runtime.update_settings_sftp_show_local_directory(a0),
            ))
        }
        "update_settings_sftp_download_directory" => {
            let a0 = arg_str(&args, 0)?;
            Ok(projection_json(
                &runtime.update_settings_sftp_download_directory(&a0),
            ))
        }
        "update_settings_sftp_conflict_action" => {
            let a0 = arg_i32(&args, 0)?;
            Ok(projection_json(
                &runtime.update_settings_sftp_conflict_action(a0),
            ))
        }
        "update_settings_sftp_external_editor" => {
            let a0 = arg_i32(&args, 0)?;
            Ok(projection_json(
                &runtime.update_settings_sftp_external_editor(a0),
            ))
        }
        "update_settings_sftp_external_editor_path" => {
            let a0 = arg_str(&args, 0)?;
            Ok(projection_json(
                &runtime.update_settings_sftp_external_editor_path(&a0),
            ))
        }
        "set_reduce_motion" => {
            let a0 = arg_bool(&args, 0)?;
            runtime
                .set_reduce_motion(a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "set_keymap_binding" => {
            let a0 = arg_str(&args, 0)?;
            let a1 = arg_str(&args, 1)?;
            runtime
                .set_keymap_binding(&a0, &a1)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "reset_keymap_binding" => {
            let a0 = arg_str(&args, 0)?;
            runtime
                .reset_keymap_binding(&a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "reset_keymap_bindings" => runtime
            .reset_keymap_bindings()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "open_master_password_dialog" => {
            let a0 = arg_str(&args, 0)?;
            Ok(projection_json(&runtime.open_master_password_dialog(&a0)))
        }
        "close_master_password_dialog" => {
            Ok(projection_json(&runtime.close_master_password_dialog()))
        }
        "update_master_password_field" => {
            let a0 = arg_str(&args, 0)?;
            let a1 = arg_str(&args, 1)?;
            Ok(projection_json(
                &runtime.update_master_password_field(&a0, &a1),
            ))
        }
        "submit_master_password_dialog" => runtime
            .submit_master_password_dialog()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "select_private_key" => {
            let a0 = arg_i32(&args, 0)?;
            Ok(projection_json(&runtime.select_private_key(a0)))
        }
        "select_proxy" => {
            let a0 = arg_i32(&args, 0)?;
            Ok(projection_json(&runtime.select_proxy(a0)))
        }
        "begin_edit_proxy" => Ok(projection_json(&runtime.begin_edit_proxy())),
        "start_new_proxy" => Ok(projection_json(&runtime.start_new_proxy())),
        "save_proxy_editor" => Ok(projection_json(&runtime.save_proxy_editor())),
        "cancel_proxy_editor" => Ok(projection_json(&runtime.cancel_proxy_editor())),
        "select_theme_manager_row" => {
            let a0 = arg_i32(&args, 0)?;
            Ok(projection_json(&runtime.select_theme_manager_row(a0)))
        }
        "apply_theme_manager_selection" => runtime
            .apply_theme_manager_selection()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "close_session_editor_modal" => Ok(projection_json(&runtime.close_session_editor_modal())),
        "request_close_session_editor_modal" => Ok(projection_json(
            &runtime.request_close_session_editor_modal(),
        )),
        "close_folder_editor" => Ok(projection_json(&runtime.close_folder_editor())),
        "set_folder_editor_inherit" => {
            let section = arg_str(&args, 0)?;
            let inherit = arg_bool(&args, 1)?;
            Ok(projection_json(
                &runtime.set_folder_editor_inherit(&section, inherit),
            ))
        }
        "save_folder_editor" => runtime
            .save_folder_editor()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "cancel_editor_login_step" => Ok(projection_json(&runtime.cancel_editor_login_step())),
        "save_editor_login_step" => runtime
            .save_editor_login_step()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "cancel_editor_tunnel_dialog" => {
            Ok(projection_json(&runtime.cancel_editor_tunnel_dialog()))
        }
        "save_editor_tunnel_dialog" => runtime
            .save_editor_tunnel_dialog()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "resolve_sftp_conflict" => {
            let a0 = arg_str(&args, 0)?;
            runtime
                .resolve_sftp_conflict(&a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        // Host-authoritative MCP consent decision. The GPUI consent dialog and
        // the legacy Slint confirm window both send [accept, dont_ask_again];
        // the Host completes the blocked `request_control` worker and projects
        // `mcp_consent_visible` / `mcp_controlling` only after this call.
        "resolve_mcp_consent" => {
            let accept = arg_bool(&args, 0)?;
            let dont_ask_again = arg_bool(&args, 1).unwrap_or(false);
            let decision = if accept {
                crate::runtime::mcp::McpConsentDecision::Accept { dont_ask_again }
            } else {
                crate::runtime::mcp::McpConsentDecision::Reject
            };
            runtime.resolve_mcp_consent(decision);
            Ok(projection_json(&runtime.projection()))
        }
        "cancel_sftp_conflict" => Ok(projection_json(&runtime.cancel_sftp_conflict())),
        "close_sftp_properties" => Ok(projection_json(&runtime.close_sftp_properties())),
        "apply_sftp_chmod_dialog" => Ok(projection_json(&runtime.apply_sftp_chmod_dialog())),
        "cancel_sftp_chmod_dialog" => Ok(projection_json(&runtime.cancel_sftp_chmod_dialog())),
        "open_sftp_properties" => Ok(projection_json(&runtime.open_sftp_properties())),
        "open_sftp_chmod_dialog" => Ok(projection_json(&runtime.open_sftp_chmod_dialog())),
        "set_mcp_port" => {
            let raw = arg_list(&args)?
                .first()
                .ok_or_else(|| "args[0] required".to_owned())?;
            let port = if let Some(text) = raw.as_str() {
                text.parse::<u16>()
                    .map_err(|_| format!("invalid MCP port `{text}`"))?
            } else {
                let n = raw
                    .as_u64()
                    .ok_or_else(|| "args[0] port required".to_owned())?;
                u16::try_from(n).map_err(|_| "args[0] u16 required".to_owned())?
            };
            runtime
                .set_mcp_port(port)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "set_mcp_api_key" => {
            let a0 = arg_str(&args, 0)?;
            runtime
                .set_mcp_api_key(&a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "open_folder_editor" => {
            let a0 = arg_str(&args, 0)?;
            runtime
                .open_folder_editor(&a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "open_folder_defaults_editor" => {
            let a0 = arg_str(&args, 0)?;
            runtime
                .open_folder_defaults_editor(&a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "open_new_folder_editor" => {
            let parent_id = arg_optional_str(&args, 0)?;
            let parent_id = parent_id
                .as_deref()
                .map(str::trim)
                .filter(|id| !id.is_empty());
            runtime
                .open_new_folder_editor(parent_id)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "update_new_folder_editor_name" => {
            let a0 = arg_str(&args, 0)?;
            Ok(projection_json(&runtime.update_new_folder_editor_name(&a0)))
        }
        "save_new_folder_editor" => runtime
            .save_new_folder_editor()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "open_private_keys_export_dialog" => {
            Ok(projection_json(&runtime.open_private_keys_export_dialog()))
        }
        "save_theme_editor" => runtime
            .save_theme_editor()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "activate_saved_session_tree_node" => {
            let a0 = arg_str(&args, 0)?;
            runtime
                .activate_saved_session_tree_node(&a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "edit_folder_defaults" => {
            let folder_id = runtime.selected_saved_folder_id.clone().unwrap_or_default();
            runtime
                .open_folder_editor(&folder_id)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "expand_panel_side" => {
            let a0 = arg_str(&args, 0)?;
            let Some(side) = panel_side_from_str(&a0) else {
                return Ok(projection_json(&runtime.projection()));
            };
            runtime
                .expand_panel_side(side)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "load_selected_saved_session_into_editor" => runtime
            .load_selected_saved_session_into_editor()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "open_selected_saved_session_in_new_tab" => runtime
            .open_selected_saved_session_in_new_tab()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "rename_saved_session" => {
            let a0 = arg_str(&args, 0)?;
            let a1 = arg_str(&args, 1)?;
            runtime
                .rename_saved_session(&a0, &a1)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "select_saved_session_by_id" => {
            let a0 = arg_str(&args, 0)?;
            Ok(projection_json(&runtime.select_saved_session_by_id(&a0)))
        }
        "start_new_saved_session_editor_in_folder" => {
            let a0 = arg_str(&args, 0)?;
            runtime
                .start_new_saved_session_editor_in_folder(&a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "toggle_panel_side_expanded" => {
            let a0 = arg_str(&args, 0)?;
            let Some(side) = panel_side_from_str(&a0) else {
                return Ok(projection_json(&runtime.projection()));
            };
            runtime
                .toggle_panel_side_expanded(side)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "toggle_panel_visible" => {
            let a0 = arg_str(&args, 0)?;
            let Some(panel) = panel_id_from_str(&a0) else {
                return Ok(projection_json(&runtime.projection()));
            };
            runtime
                .toggle_panel_visible(panel)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "update_selected_saved_session_from_active" => runtime
            .update_selected_saved_session_from_active()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "update_session_search" => {
            let a0 = arg_str(&args, 0)?;
            Ok(projection_json(&runtime.update_session_search(&a0)))
        }
        // --- D38 Remote Shell wiring: additive dispatch surface ---------------
        //
        // The out-of-process Shell (`remote_shell.rs`) needs Host methods for
        // the MainWindow callbacks that were previously only wired in-process
        // (`bootstrap.rs`). Each arm below forwards to an existing `AppRuntime`
        // method; only the argument decoding / viewport-row translation is new.
        //
        // Terminal clipboard / selection / search.
        "copy_active_terminal_selection" => runtime
            .copy_active_terminal_selection()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "terminal_clipboard_text" => {
            Ok(Value::String(runtime.terminal_clipboard_text().to_owned()))
        }
        "paste_text_into_terminal" => {
            let a0 = arg_str(&args, 0)?;
            runtime
                .paste_text_into_terminal(&a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "paste_terminal_clipboard" => runtime
            .paste_terminal_clipboard()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "paste_text_into_terminal_bracketed" => {
            let a0 = arg_str(&args, 0)?;
            runtime
                .paste_text_into_terminal_bracketed(&a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "paste_cross_pane" => Ok(projection_json(&runtime.paste_cross_pane())),
        "find_in_active_terminal" => {
            let a0 = arg_str(&args, 0)?;
            runtime
                .find_in_active_terminal(&a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "activate_terminal_find_across_match" => {
            let index = usize::try_from(arg_i32(&args, 0)?).unwrap_or(0);
            runtime
                .activate_terminal_find_across_match(index)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        // The Shell reports logical-pixel pointer positions turned into
        // (column, viewport-row); the Host owns the scrollback mapping.
        "begin_active_terminal_selection_at" => {
            let column = arg_u16(&args, 0)?;
            let row = terminal_absolute_row(runtime, arg_i32(&args, 1)?)?;
            runtime
                .begin_active_terminal_selection(column, row)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "update_active_terminal_selection_at" => {
            let column = arg_u16(&args, 0)?;
            let row = terminal_absolute_row(runtime, arg_i32(&args, 1)?)?;
            runtime
                .update_active_terminal_selection(column, row)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "select_word_in_active_terminal_at" => {
            let column = arg_u16(&args, 0)?;
            let row = terminal_absolute_row(runtime, arg_i32(&args, 1)?)?;
            runtime
                .select_word_in_active_terminal(column, row)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "select_line_in_active_terminal_at" => {
            let column = arg_u16(&args, 0)?;
            let row = terminal_absolute_row(runtime, arg_i32(&args, 1)?)?;
            runtime
                .select_line_in_active_terminal(column, row)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "scroll_active_terminal_to_line" => {
            let line = arg_i32(&args, 0)?;
            runtime
                .scroll_active_terminal_to_line(line)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "send_active_terminal_key" => {
            let text = arg_str(&args, 0)?;
            let ctrl = arg_bool(&args, 1)?;
            let alt = arg_bool(&args, 2)?;
            let shift = arg_bool(&args, 3)?;
            let meta = arg_bool(&args, 4)?;
            runtime
                .send_active_terminal_key(&text, ctrl, alt, shift, meta)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "send_active_terminal_key_fast" => {
            let text = arg_str(&args, 0)?;
            let ctrl = arg_bool(&args, 1)?;
            let alt = arg_bool(&args, 2)?;
            let shift = arg_bool(&args, 3)?;
            let meta = arg_bool(&args, 4)?;
            runtime
                .send_active_terminal_key_fast(&text, ctrl, alt, shift, meta)
                .map_err(|e| e.to_string())
        }
        "scroll_active_terminal_fast" => {
            let delta = arg_i32(&args, 0)?;
            runtime
                .scroll_active_terminal_fast(delta)
                .map_err(|e| e.to_string())
        }
        "scroll_active_terminal_to_bottom_fast" => runtime
            .scroll_active_terminal_to_bottom_fast()
            .map_err(|e| e.to_string()),
        "scroll_active_terminal_to_line_fast" => {
            let line = arg_i32(&args, 0)?;
            runtime
                .scroll_active_terminal_to_line_fast(line)
                .map_err(|e| e.to_string())
        }
        "scroll_pane_terminal_to_line_fast" => {
            let window_id = arg_u64(&args, 0)?;
            let pane_id = arg_u64(&args, 1)?;
            let line = arg_i32(&args, 2)?;
            runtime
                .scroll_pane_terminal_to_line_fast(window_id, pane_id, line)
                .map_err(|e| e.to_string())
        }
        "begin_active_terminal_selection_at_fast" => {
            let column = u16::try_from(arg_i32(&args, 0)?.max(0)).unwrap_or(u16::MAX);
            let row = terminal_absolute_row(runtime, arg_i32(&args, 1)?)?;
            runtime
                .begin_active_terminal_selection_fast(column, row)
                .map_err(|e| e.to_string())
        }
        "update_active_terminal_selection_at_fast" => {
            let column = u16::try_from(arg_i32(&args, 0)?.max(0)).unwrap_or(u16::MAX);
            let row = terminal_absolute_row(runtime, arg_i32(&args, 1)?)?;
            runtime
                .update_active_terminal_selection_fast(column, row)
                .map_err(|e| e.to_string())
        }
        "finish_active_terminal_selection_fast" => runtime
            .finish_active_terminal_selection_fast()
            .map_err(|e| e.to_string()),
        "select_word_in_active_terminal_at_fast" => {
            let column = u16::try_from(arg_i32(&args, 0)?.max(0)).unwrap_or(u16::MAX);
            let row = terminal_absolute_row(runtime, arg_i32(&args, 1)?)?;
            runtime
                .select_word_in_active_terminal_fast(column, row)
                .map_err(|e| e.to_string())
        }
        "select_line_in_active_terminal_at_fast" => {
            let column = u16::try_from(arg_i32(&args, 0)?.max(0)).unwrap_or(u16::MAX);
            let row = terminal_absolute_row(runtime, arg_i32(&args, 1)?)?;
            runtime
                .select_line_in_active_terminal_fast(column, row)
                .map_err(|e| e.to_string())
        }
        "start_input_sync_mode" => {
            let a0 = arg_str(&args, 0)?;
            runtime
                .start_input_sync_mode(&a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "toggle_tab_receives_key_input" => {
            let a0 = arg_str(&args, 0)?;
            runtime
                .toggle_tab_receives_key_input(&a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "prepare_tab_context_menu" => {
            let a0 = arg_str(&args, 0)?;
            Ok(projection_json(&runtime.prepare_tab_context_menu(&a0)))
        }
        "rename_tab" => {
            let tab_id = arg_str(&args, 0)?;
            let title = arg_str(&args, 1)?;
            runtime
                .rename_tab(&tab_id, &title)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "move_tab_to_pane" => {
            let tab_id = arg_str(&args, 0)?;
            let pane_id = arg_u64(&args, 1)?;
            runtime
                .move_tab_to_pane(&tab_id, pane_id)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        // SFTP pane surface.
        "select_sftp_row" => {
            let index = arg_i32(&args, 0)?;
            let ctrl = arg_bool(&args, 1)?;
            let shift = arg_bool(&args, 2)?;
            Ok(projection_json(
                &runtime.select_sftp_row(index, ctrl, shift),
            ))
        }
        "chmod_sftp_selected" => {
            let permissions = arg_str(&args, 0)?;
            runtime
                .chmod_sftp_selected(&permissions)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "set_sftp_column_ratio" => {
            let ratio = arg_f32(&args, 0)?;
            Ok(projection_json(&runtime.set_sftp_column_ratio(ratio)))
        }
        "switch_active_tab_to_sftp" => runtime
            .switch_active_tab_to_sftp()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "switch_tab_to_sftp" => {
            let a0 = arg_str(&args, 0)?;
            runtime
                .switch_tab_to_sftp(&a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "switch_tab_to_terminal" => {
            let a0 = arg_str(&args, 0)?;
            runtime
                .switch_tab_to_terminal(&a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        // SFTP operation dialogs pass four form fields; set them first.
        "upload_sftp_file"
        | "download_sftp_file"
        | "create_sftp_directory"
        | "rename_sftp_path"
        | "chmod_sftp_path"
        | "start_sftp_remote_edit" => {
            let local_path = arg_str(&args, 0)?;
            let remote_target = arg_str(&args, 1)?;
            let secondary_target = arg_str(&args, 2)?;
            let permissions = arg_str(&args, 3)?;
            let _ = runtime.set_sftp_operation_inputs(
                &local_path,
                &remote_target,
                &secondary_target,
                &permissions,
            );
            let result = match method {
                "upload_sftp_file" => runtime.upload_sftp_file(),
                "download_sftp_file" => runtime.download_sftp_file(),
                "create_sftp_directory" => runtime.create_sftp_directory(),
                "rename_sftp_path" => runtime.rename_sftp_path(),
                "chmod_sftp_path" => runtime.chmod_sftp_path(),
                _ => runtime.start_sftp_remote_edit(),
            };
            result
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "upload_local_selection_to_remote" => {
            let policy = arg_str(&args, 0)?;
            runtime
                .upload_local_selection_to_remote(&policy)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "upload_local_path_to_remote" => {
            let path = arg_str(&args, 0)?;
            let policy = arg_str(&args, 1)?;
            runtime
                .upload_local_path_to_remote(&path, &policy)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "download_sftp_selection_to" => {
            let local_dir = arg_str(&args, 0)?;
            let policy = arg_str(&args, 1)?;
            runtime
                .download_sftp_selection_to(&local_dir, &policy)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "sftp_upload_dir_override" => {
            runtime.sftp_upload_dir_override = runtime.sftp_selected_directory();
            Ok(projection_json(&runtime.projection()))
        }
        // Clipboard text for the "Copy Path" menu entries (the Shell owns the
        // OS clipboard).
        "sftp_copy_paths_text" => Ok(Value::String(runtime.sftp_selected_paths().join("\n"))),
        "local_copy_paths_text" => Ok(Value::String(
            runtime
                .local_selected_paths()
                .iter()
                .map(|path| path.display().to_string())
                .collect::<Vec<_>>()
                .join("\n"),
        )),
        "sftp_current_path_text" => Ok(Value::String(runtime.sftp_path.clone())),
        "local_current_path_text" => {
            Ok(Value::String(runtime.local_pane.dir.display().to_string()))
        }
        // Context-menu actions that only touch runtime state. Dialog-opening
        // entries are handled by the Shell (in-window path dialogs).
        "sftp_menu_action" => {
            let action = arg_str(&args, 0)?;
            let local_scope = arg_bool(&args, 1).unwrap_or(false);
            match action.as_str() {
                "switch-to-terminal" => runtime
                    .switch_active_tab_to_terminal()
                    .map(|p| projection_json(&p))
                    .map_err(|e| e.to_string()),
                "open" => runtime
                    .activate_sftp_entry()
                    .map(|p| projection_json(&p))
                    .map_err(|e| e.to_string()),
                "edit" => runtime
                    .edit_sftp_selected()
                    .map(|p| projection_json(&p))
                    .map_err(|e| e.to_string()),
                "properties" => Ok(projection_json(&runtime.open_sftp_properties())),
                "chmod" | "chmod-selection" => {
                    Ok(projection_json(&runtime.open_sftp_chmod_dialog()))
                }
                "move-selection" => runtime
                    .move_local_selection_to_remote()
                    .map(|p| projection_json(&p))
                    .map_err(|e| e.to_string()),
                "copy" => Ok(projection_json(&if local_scope {
                    runtime.copy_local_selection_to_clipboard()
                } else {
                    runtime.copy_remote_selection_to_clipboard()
                })),
                "copy-local" => Ok(projection_json(
                    &runtime.copy_local_selection_to_clipboard(),
                )),
                "delete-local-selection" => runtime
                    .delete_local_selection()
                    .map(|p| projection_json(&p))
                    .map_err(|e| e.to_string()),
                "paste-into-remote" => {
                    Ok(projection_json(&runtime.paste_file_clipboard_into_remote()))
                }
                "paste-into-local" => {
                    Ok(projection_json(&runtime.paste_file_clipboard_into_local()))
                }
                "refresh" => {
                    if local_scope {
                        Ok(projection_json(&runtime.refresh_local_pane()))
                    } else {
                        runtime
                            .refresh_active_sftp_listing()
                            .map(|p| projection_json(&p))
                            .map_err(|e| e.to_string())
                    }
                }
                "local-refresh" => Ok(projection_json(&runtime.refresh_local_pane())),
                "local-home" => Ok(projection_json(&runtime.open_local_home())),
                "toggle-hidden" => Ok(projection_json(&if local_scope {
                    runtime.toggle_local_hidden()
                } else {
                    runtime.toggle_sftp_hidden_files()
                })),
                "local-toggle-hidden" => Ok(projection_json(&runtime.toggle_local_hidden())),
                "up" => runtime
                    .open_sftp_parent()
                    .map(|p| projection_json(&p))
                    .map_err(|e| e.to_string()),
                "home" => runtime
                    .open_sftp_path("/")
                    .map(|p| projection_json(&p))
                    .map_err(|e| e.to_string()),
                other => Err(format!("unsupported SFTP menu action `{other}`")),
            }
        }
        // Drag payloads: the Shell builds an in-process `data-transfer`; the
        // Host resolves the selected paths and the drag modifiers.
        "sftp_drag_payload" => {
            let side = arg_str(&args, 0)?;
            let paths: Vec<String> = if side == "local" {
                runtime
                    .local_selected_paths()
                    .iter()
                    .map(|path| path.display().to_string())
                    .collect()
            } else {
                runtime.sftp_selected_paths()
            };
            Ok(json!({
                "paths": paths,
                "ctrl": runtime.drag_ctrl,
                "shift": runtime.drag_shift,
            }))
        }
        "drop_on_local" => {
            let side = arg_optional_str(&args, 0)?;
            let paths = arg_string_list(&args, 1)?;
            let ctrl = arg_bool(&args, 2)?;
            let shift = arg_bool(&args, 3)?;
            let projection = match side.as_deref() {
                Some("local") => {
                    let paths: Vec<std::path::PathBuf> =
                        paths.iter().map(std::path::PathBuf::from).collect();
                    let same_volume = paths.iter().all(|path| {
                        crate::runtime::same_local_volume(path, &runtime.local_pane.dir)
                    });
                    runtime.drop_local_paths_on_local(
                        &paths,
                        crate::runtime::resolve_drop_move(same_volume, ctrl, shift),
                    )
                }
                Some("remote") => {
                    let paths: Vec<std::path::PathBuf> =
                        paths.iter().map(std::path::PathBuf::from).collect();
                    let entries = runtime.clipboard_remote_entries(&paths);
                    runtime
                        .drop_remote_entries_on_local(
                            &entries,
                            crate::runtime::resolve_drop_move(false, ctrl, shift),
                        )
                        .map_err(|e| e.to_string())?
                }
                _ => {
                    let paths: Vec<std::path::PathBuf> =
                        paths.iter().map(std::path::PathBuf::from).collect();
                    runtime.drop_local_paths_on_local(&paths, false)
                }
            };
            Ok(projection_json(&projection))
        }
        "drop_on_remote" => {
            let side = arg_optional_str(&args, 0)?;
            let index = arg_i32(&args, 1)?;
            let paths = arg_string_list(&args, 2)?;
            let ctrl = arg_bool(&args, 3)?;
            let shift = arg_bool(&args, 4)?;
            let target = runtime
                .sftp_visible_entry_at(index)
                .filter(|entry| matches!(entry.kind, yshell_sftp::FsEntryKind::Directory))
                .map(|entry| entry.path)
                .unwrap_or_else(|| runtime.sftp_path.clone());
            let projection = match side.as_deref() {
                Some("local") => {
                    let paths: Vec<std::path::PathBuf> =
                        paths.iter().map(std::path::PathBuf::from).collect();
                    runtime
                        .drop_local_paths_on_remote(
                            &paths,
                            &target,
                            crate::runtime::resolve_drop_move(false, ctrl, shift),
                        )
                        .map_err(|e| e.to_string())?
                }
                Some("remote") => {
                    let paths: Vec<std::path::PathBuf> =
                        paths.iter().map(std::path::PathBuf::from).collect();
                    let entries = runtime.clipboard_remote_entries(&paths);
                    runtime
                        .drop_remote_entries_on_remote(
                            &entries,
                            &target,
                            crate::runtime::resolve_drop_move(true, ctrl, shift),
                        )
                        .map_err(|e| e.to_string())?
                }
                _ => {
                    let paths: Vec<std::path::PathBuf> =
                        paths.iter().map(std::path::PathBuf::from).collect();
                    runtime
                        .drop_external_paths_on_remote(&paths, &target)
                        .map_err(|e| e.to_string())?
                }
            };
            Ok(projection_json(&projection))
        }
        // Local pane.
        "refresh_local_pane" => Ok(projection_json(&runtime.refresh_local_pane())),
        "retry_local_pane" => Ok(projection_json(&runtime.retry_local_pane())),
        "open_local_path" => {
            let a0 = arg_str(&args, 0)?;
            Ok(projection_json(&runtime.open_local_path(&a0)))
        }
        "open_local_parent" => Ok(projection_json(&runtime.open_local_parent())),
        "open_local_home" => Ok(projection_json(&runtime.open_local_home())),
        "toggle_local_hidden" => Ok(projection_json(&runtime.toggle_local_hidden())),
        "toggle_local_collapsed" => Ok(projection_json(&runtime.toggle_local_collapsed())),
        "sort_local_by" => {
            let a0 = arg_str(&args, 0)?;
            Ok(projection_json(&runtime.sort_local_by(&a0)))
        }
        "select_local_row" => {
            let index = arg_i32(&args, 0)?;
            let ctrl = arg_bool(&args, 1)?;
            let shift = arg_bool(&args, 2)?;
            Ok(projection_json(
                &runtime.select_local_row(index, ctrl, shift),
            ))
        }
        "activate_local_row" => {
            let index = arg_i32(&args, 0)?;
            Ok(projection_json(&runtime.activate_local_row(index)))
        }
        "delete_local_selection" => runtime
            .delete_local_selection()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "copy_selection_to_clipboard" => {
            Ok(projection_json(&runtime.copy_selection_to_clipboard()))
        }
        "cut_selection_to_clipboard" => Ok(projection_json(&runtime.cut_selection_to_clipboard())),
        // Transfers drawer.
        "toggle_transfer_drawer" => Ok(projection_json(&runtime.toggle_transfer_drawer())),
        "open_transfer_drawer" => Ok(projection_json(&runtime.open_transfer_drawer())),
        "pause_sftp_transfer" => {
            let a0 = arg_str(&args, 0)?;
            runtime
                .pause_sftp_transfer(&a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "resume_sftp_transfer" => {
            let a0 = arg_str(&args, 0)?;
            runtime
                .resume_sftp_transfer(&a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "retry_sftp_transfer" => {
            let a0 = arg_str(&args, 0)?;
            runtime
                .retry_sftp_transfer(&a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "cancel_sftp_transfer" => {
            let a0 = arg_str(&args, 0)?;
            runtime
                .cancel_sftp_transfer(&a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "remove_sftp_transfer" => {
            let a0 = arg_str(&args, 0)?;
            runtime
                .remove_sftp_transfer(&a0)
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "clear_completed_sftp_transfers" => runtime
            .clear_completed_sftp_transfers()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "pause_all_sftp_transfers" => Ok(projection_json(&runtime.pause_all_sftp_transfers())),
        "resume_all_sftp_transfers" => Ok(projection_json(&runtime.resume_all_sftp_transfers())),
        "start_tunnel" => {
            let a0 = arg_str(&args, 0)?;
            Ok(projection_json(&runtime.start_tunnel(&a0)))
        }
        "stop_tunnel" => {
            let a0 = arg_str(&args, 0)?;
            Ok(projection_json(&runtime.stop_tunnel(&a0)))
        }
        "add_tunnel_from_dock_panel" => Ok(projection_json(&runtime.add_tunnel_from_dock_panel())),
        // Panels (dock layout).
        "panel_area_resized" => {
            let width = arg_f32(&args, 0)?;
            let height = arg_f32(&args, 1)?;
            Ok(projection_json(&runtime.set_panel_area_size(width, height)))
        }
        "panel_action" => {
            let id = arg_str(&args, 0)?;
            let action = arg_str(&args, 1)?;
            let Some(panel) = panel_id_from_str(&id) else {
                return Ok(projection_json(&runtime.projection()));
            };
            let result = match action.as_str() {
                "move-left" => runtime.move_panel(panel, yshell_config::PanelSide::Left, None),
                "move-right" => runtime.move_panel(panel, yshell_config::PanelSide::Right, None),
                "move-bottom" => runtime.move_panel(panel, yshell_config::PanelSide::Bottom, None),
                "move-left-top" => {
                    runtime.move_panel_to_slot(panel, yshell_config::DockSlot::LeftTop)
                }
                "move-left-bottom" => {
                    runtime.move_panel_to_slot(panel, yshell_config::DockSlot::LeftBottom)
                }
                "move-bottom-left" => {
                    runtime.move_panel_to_slot(panel, yshell_config::DockSlot::BottomLeft)
                }
                "move-right-top" => {
                    runtime.move_panel_to_slot(panel, yshell_config::DockSlot::RightTop)
                }
                "move-right-bottom" => {
                    runtime.move_panel_to_slot(panel, yshell_config::DockSlot::RightBottom)
                }
                "move-bottom-right" => {
                    runtime.move_panel_to_slot(panel, yshell_config::DockSlot::BottomRight)
                }
                "collapse" => runtime.set_panel_collapsed(panel, true),
                "expand" => runtime.set_panel_collapsed(panel, false),
                "collapse-toggle" => runtime.toggle_panel_collapsed(panel),
                "hide" => runtime.hide_panel(panel),
                _ => Ok(runtime.projection()),
            };
            result
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "panel_width_preview" => {
            let side = arg_str(&args, 0)?;
            let width = arg_f32(&args, 1)?;
            let Some(side) = panel_side_from_str(&side) else {
                return Ok(projection_json(&runtime.projection()));
            };
            Ok(projection_json(
                &runtime.preview_panel_side_width(side, width),
            ))
        }
        "panel_width_commit" | "panel_split_commit" => runtime
            .commit_panel_layout()
            .map(|p| projection_json(&p))
            .map_err(|e| e.to_string()),
        "panel_split_preview" => {
            let side = arg_str(&args, 0)?;
            let boundary = usize::try_from(arg_i32(&args, 1)?).unwrap_or(usize::MAX);
            let y = arg_f32(&args, 2)?;
            let Some(side) = panel_side_from_str(&side) else {
                return Ok(projection_json(&runtime.projection()));
            };
            Ok(projection_json(
                &runtime.preview_panel_split_pixels(side, boundary, y),
            ))
        }
        "panel_drag_start" | "panel_drag_move" | "panel_drag_drop" => {
            let id = arg_str(&args, 0)?;
            let x = arg_f32(&args, 1)?;
            let y = arg_f32(&args, 2)?;
            let Some(panel) = panel_id_from_str(&id) else {
                return Ok(projection_json(&runtime.projection()));
            };
            let result = match method {
                "panel_drag_start" => Ok(runtime.panel_drag_start(panel, x, y)),
                "panel_drag_move" => Ok(runtime.panel_drag_move(panel, x, y)),
                _ => runtime.panel_drag_drop(panel, x, y),
            };
            result
                .map(|p| projection_json(&p))
                .map_err(|e| e.to_string())
        }
        "panel_drag_cancel" => Ok(projection_json(&runtime.panel_drag_cancel())),
        // Window / viewport reporting (PTY sizing + DPI).
        "note_terminal_viewport_size" => {
            let columns = arg_u16(&args, 0)?;
            let rows = arg_u16(&args, 1)?;
            runtime.note_terminal_viewport_size(columns, rows);
            Ok(Value::Null)
        }
        "sync_active_terminal_size" => {
            let columns = arg_u16(&args, 0)?;
            let rows = arg_u16(&args, 1)?;
            match runtime.sync_active_terminal_size_passive(columns, rows) {
                Ok(Some(projection)) => Ok(projection_json(&projection)),
                Ok(None) => Ok(projection_json(&runtime.projection())),
                Err(error) => Err(error.to_string()),
            }
        }
        // D38 多窗口：Shell 每个窗口各自上报视口，Host 按窗口解析该窗口的活动会话。
        "sync_window_terminal_size" => {
            let window_id = arg_u64(&args, 0)?;
            let columns = arg_u16(&args, 1)?;
            let rows = arg_u16(&args, 2)?;
            match runtime.sync_window_terminal_size(window_id, columns, rows, false) {
                Ok(changed) => Ok(Value::Bool(changed)),
                Err(error) => Err(error.to_string()),
            }
        }
        // D38 分屏：Shell 上报次 pane 视口，Host 同步该窗口次会话的 PTY 尺寸。
        "sync_window_secondary_terminal_size" => {
            let window_id = arg_u64(&args, 0)?;
            let columns = arg_u16(&args, 1)?;
            let rows = arg_u16(&args, 2)?;
            match runtime.sync_window_secondary_terminal_size(window_id, columns, rows) {
                Ok(changed) => Ok(Value::Bool(changed)),
                Err(error) => Err(error.to_string()),
            }
        }
        // Stage F（Q7）：按分屏叶（pane id）同步该叶自己会话的 PTY 尺寸；
        // >2 叶时每个叶子的终端都能跟随自己的内容视口 resize。
        "sync_window_pane_terminal_size" => {
            let window_id = arg_u64(&args, 0)?;
            let pane_id = arg_u64(&args, 1)?;
            let columns = arg_u16(&args, 2)?;
            let rows = arg_u16(&args, 3)?;
            match runtime.sync_window_pane_terminal_size(window_id, pane_id, columns, rows) {
                Ok(changed) => Ok(Value::Bool(changed)),
                Err(error) => Err(error.to_string()),
            }
        }
        // D38 渲染对齐：该窗口活动会话冻结的终端外观（调色板 + 字体 + 字号）。
        // 与 in-process 的 `window_terminal_appearance` 同一数据源；Shell 用它
        // 同步自己的渲染器（字号变化后由 Shell 重新上报视口/PTY 尺寸）。
        "window_terminal_appearance" => {
            let window_id = arg_u64(&args, 0)?;
            match runtime.window_terminal_appearance(window_id) {
                Some(appearance) => {
                    serde_json::to_value(WireTerminalAppearance::from_runtime(&appearance))
                        .map_err(|error| error.to_string())
                }
                None => Ok(Value::Null),
            }
        }
        // Misc Shell surface.
        "quick_connect_copied_status" => {
            let a0 = arg_str(&args, 0)?;
            Ok(projection_json(&runtime.quick_connect_copied_status(&a0)))
        }
        "connection_overlay_error_text" => {
            Ok(Value::String(runtime.connection_overlay_error_text()))
        }
        // --- Plugin UI / settings / session provider -------------------------
        "plugin_set_enabled" => {
            let id = arg_str(&args, 0)?;
            let enabled = arg_bool(&args, 1)?;
            runtime.plugin_set_enabled(&id, enabled)
        }
        "plugin_retry" => {
            let id = arg_str(&args, 0)?;
            runtime.plugin_retry(&id)
        }
        "plugin_refresh" => runtime.plugin_refresh(),
        "plugin_install" => {
            let source = arg_str(&args, 0)?;
            runtime.plugin_install(&source)
        }
        "plugin_uninstall" => {
            let id = arg_str(&args, 0)?;
            runtime.plugin_uninstall(&id)
        }
        "plugin_setting_update" => {
            let id = arg_str(&args, 0)?;
            let key = arg_str(&args, 1)?;
            let value = match arg_list(&args)?.get(2) {
                Some(Value::String(text)) => text.clone(),
                Some(Value::Bool(flag)) => flag.to_string(),
                Some(Value::Number(number)) => number.to_string(),
                _ => return Err("args[2] string required".to_owned()),
            };
            runtime.plugin_setting_update(&id, &key, &value)
        }
        "plugin_setting_save" => {
            let id = arg_str(&args, 0)?;
            runtime.plugin_setting_save(&id)
        }
        "plugin_setting_cancel" => {
            let id = arg_str(&args, 0)?;
            runtime.plugin_setting_cancel(&id)
        }
        "plugin_ui_prompt_submit" => {
            let prompt_id = arg_str(&args, 0)?;
            let revision = arg_u64(&args, 1)?;
            let raw = arg_list(&args)?
                .get(2)
                .ok_or_else(|| "args[2] answer_json required".to_owned())?
                .clone();
            let answer_json = match raw {
                Value::String(text) => text,
                other => other.to_string(),
            };
            let window_id = arg_optional_u64(&args, 3)?;
            runtime.plugin_ui_prompt_submit(&prompt_id, revision, &answer_json, window_id)
        }
        "plugin_ui_prompt_cancel" => {
            let prompt_id = arg_str(&args, 0)?;
            let revision = arg_u64(&args, 1)?;
            let window_id = arg_optional_u64(&args, 2)?;
            runtime.plugin_ui_prompt_cancel(&prompt_id, revision, window_id)
        }
        "plugin_ui_asset" => {
            let asset_id = arg_str(&args, 0)?;
            let revision = arg_u64(&args, 1)?;
            runtime.plugin_ui_asset(&asset_id, revision)
        }
        "plugin_session_start" => {
            let plugin_id = arg_str(&args, 0)?;
            let window_id = arg_u64(&args, 1)?;
            runtime.plugin_session_start(&plugin_id, window_id)
        }
        "plugin_panel_describe" => runtime.plugin_panel_describe(),
        "plugin_panel_action" => {
            let plugin_id = arg_str(&args, 0)?;
            let panel_id = arg_str(&args, 1)?;
            let action = arg_str(&args, 2)?;
            let raw = arg_list(&args)?.get(3).cloned().unwrap_or(Value::Null);
            let payload_json = match raw {
                Value::Null => String::new(),
                Value::String(text) => text,
                other => other.to_string(),
            };
            runtime.plugin_panel_action(&plugin_id, &panel_id, &action, &payload_json)
        }
        "plugin_panel_open" => {
            let plugin_id = arg_str(&args, 0)?;
            let panel_id = arg_str(&args, 1)?;
            runtime.plugin_panel_open(&plugin_id, &panel_id)
        }

        other => super::dialog_dispatch::dispatch(runtime, other, args),
    }
}

pub(crate) fn arg_list(args: &Value) -> Result<&Vec<Value>, String> {
    args.as_array()
        .ok_or_else(|| "args must be a JSON array".into())
}

pub(crate) fn arg_str(args: &Value, index: usize) -> Result<String, String> {
    arg_list(args)?
        .get(index)
        .and_then(|v| v.as_str())
        .map(str::to_owned)
        .ok_or_else(|| format!("args[{index}] string required"))
}

pub(crate) fn arg_u64(args: &Value, index: usize) -> Result<u64, String> {
    let v = arg_list(args)?
        .get(index)
        .ok_or_else(|| format!("args[{index}] required"))?;
    v.as_u64()
        .or_else(|| v.as_i64().map(|i| i as u64))
        .ok_or_else(|| format!("args[{index}] integer required"))
}

pub(crate) fn arg_i32(args: &Value, index: usize) -> Result<i32, String> {
    let v = arg_list(args)?
        .get(index)
        .ok_or_else(|| format!("args[{index}] required"))?;
    v.as_i64()
        .and_then(|i| i32::try_from(i).ok())
        .ok_or_else(|| format!("args[{index}] i32 required"))
}

pub(crate) fn arg_bool(args: &Value, index: usize) -> Result<bool, String> {
    arg_list(args)?
        .get(index)
        .and_then(|v| v.as_bool())
        .ok_or_else(|| format!("args[{index}] bool required"))
}

pub(crate) fn arg_u16(args: &Value, index: usize) -> Result<u16, String> {
    let value = arg_u64(args, index)?;
    u16::try_from(value).map_err(|_| format!("args[{index}] u16 required"))
}

/// Optional unsigned integer argument (`null` / missing means "not provided").
fn arg_optional_u64(args: &Value, index: usize) -> Result<Option<u64>, String> {
    match arg_list(args)?.get(index) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_u64()
            .or_else(|| value.as_i64().and_then(|number| u64::try_from(number).ok()))
            .map(Some)
            .ok_or_else(|| format!("args[{index}] integer required")),
    }
}

/// Optional string argument (`null` / missing means "not provided").
fn arg_optional_str(args: &Value, index: usize) -> Result<Option<String>, String> {
    match arg_list(args)?.get(index) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_str()
            .map(|text| Some(text.to_owned()))
            .ok_or_else(|| format!("args[{index}] string required")),
    }
}

/// JSON array of strings (drag payload paths).
fn arg_string_list(args: &Value, index: usize) -> Result<Vec<String>, String> {
    arg_list(args)?
        .get(index)
        .and_then(|value| value.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_owned))
                .collect()
        })
        .ok_or_else(|| format!("args[{index}] string array required"))
}

/// Translate a viewport row reported by the Shell into the scrollback-absolute
/// terminal row used by the selection API.
fn terminal_absolute_row(runtime: &AppRuntime, viewport_row: i32) -> Result<u16, String> {
    let metrics = runtime
        .active_terminal_viewport_metrics()
        .ok_or_else(|| "no active terminal session".to_owned())?;
    let row = metrics
        .top_absolute_row
        .saturating_add(usize::try_from(viewport_row.max(0)).unwrap_or(usize::MAX));
    u16::try_from(row).map_err(|_| "terminal row out of range".to_owned())
}

fn arg_f32(args: &Value, index: usize) -> Result<f32, String> {
    let v = arg_list(args)?
        .get(index)
        .ok_or_else(|| format!("args[{index}] required"))?;
    v.as_f64()
        .map(|f| f as f32)
        .ok_or_else(|| format!("args[{index}] number required"))
}

fn panel_id_from_str(id: &str) -> Option<yshell_config::PanelId> {
    match id {
        "sessions" => Some(yshell_config::PanelId::Sessions),
        "local" => Some(yshell_config::PanelId::Local),
        "sftp" => Some(yshell_config::PanelId::Sftp),
        "tunnels" => Some(yshell_config::PanelId::Tunnels),
        "quick_commands" => Some(yshell_config::PanelId::QuickCommands),
        "transfers" => Some(yshell_config::PanelId::Transfers),
        "plugins" => Some(yshell_config::PanelId::Plugins),
        _ => None,
    }
}

fn panel_side_from_str(side: &str) -> Option<yshell_config::PanelSide> {
    match side {
        "left" => Some(yshell_config::PanelSide::Left),
        "right" => Some(yshell_config::PanelSide::Right),
        "bottom" => Some(yshell_config::PanelSide::Bottom),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use tempfile::TempDir;

    use crate::runtime::AppRuntime;

    /// The D38 render-parity arms are additive: without a live session they
    /// report "nothing to sync" instead of failing the Shell.
    #[test]
    fn render_parity_arms_are_safe_without_sessions() {
        // `AppRuntime` + this (very large) dispatch function both need generous
        // debug-build stack frames, so the body runs on an explicit thread.
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(|| {
                let temp = TempDir::new().expect("tempdir");
                let mut runtime = AppRuntime::new_with_keychain(temp.path().to_path_buf(), None)
                    .expect("runtime");
                runtime.register_window(0);
                let appearance = dispatch(&mut runtime, "window_terminal_appearance", json!([0]))
                    .expect("appearance dispatch");
                assert!(
                    appearance.is_null(),
                    "a window without an active session has no appearance"
                );
                let secondary = dispatch(
                    &mut runtime,
                    "sync_window_secondary_terminal_size",
                    json!([0, 80, 24]),
                )
                .expect("secondary size dispatch");
                assert_eq!(secondary, Value::Bool(false));
            })
            .expect("spawn test thread")
            .join()
            .expect("join test thread");
    }

    /// `set_resident_in_tray([bool])` persists `[ui] resident_in_tray` on the
    /// Host, projects it back and leaves MCP untouched.
    #[test]
    fn set_resident_in_tray_arm_persists_and_projects_without_touching_mcp() {
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(|| {
                let temp = TempDir::new().expect("tempdir");
                let mut runtime = AppRuntime::new_with_keychain(temp.path().to_path_buf(), None)
                    .expect("runtime");
                let on = dispatch(&mut runtime, "set_resident_in_tray", json!([true]))
                    .expect("set_resident_in_tray(true)");
                assert_eq!(on["settings_resident_in_tray"], Value::Bool(true));
                // 常驻独立于 MCP：不会启用 MCP，也不改 mcp_enabled 的投影值。
                assert_eq!(on["settings_mcp_enabled"], Value::Bool(false));
                assert!(runtime.resident_in_tray());
                assert!(!runtime.mcp_enabled());

                let off = dispatch(&mut runtime, "set_resident_in_tray", json!([false]))
                    .expect("set_resident_in_tray(false)");
                assert_eq!(off["settings_resident_in_tray"], Value::Bool(false));
                assert!(!runtime.resident_in_tray());

                // 非 bool 参数被拒绝（与其他 bool 开关一致）。
                assert!(dispatch(&mut runtime, "set_resident_in_tray", json!([])).is_err());
            })
            .expect("spawn test thread")
            .join()
            .expect("join test thread");
    }

    /// Saved Sessions drag/drop: `move_saved_session_to_folder([session_id,
    /// folder_id?])` is Host-authoritative, persists the move and returns the
    /// updated projection; invalid targets fail without faking success.
    #[test]
    fn move_saved_session_to_folder_dispatch_is_host_authoritative() {
        use yshell_config::{ConfigDocument, ConfigStore, FolderProfile, SessionProfile};
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(|| {
                let temp = TempDir::new().expect("tempdir");
                let store = ConfigStore::new(temp.path());
                let mut document = ConfigDocument::default();
                let mut root = FolderProfile::new("saved-sessions", "Saved Sessions");
                root.sessions
                    .push(SessionProfile::new("saved-one", "One", "one.example.test"));
                let mut prod = FolderProfile::new("folder-prod", "Prod");
                prod.sessions
                    .push(SessionProfile::new("saved-db", "DB", "db.example.test"));
                root.folders.push(prod);
                document.folders.push(root);
                store.save_all(&document).expect("save config");
                let mut runtime = AppRuntime::new_with_keychain(temp.path().to_path_buf(), None)
                    .expect("runtime");

                let moved = dispatch(
                    &mut runtime,
                    "move_saved_session_to_folder",
                    json!(["saved-one", "folder-prod"]),
                )
                .expect("move dispatch");
                assert_eq!(moved["status_kind"], "session-moved");
                let rows = moved["session_tree_rows"].as_array().expect("tree rows");
                let prod_index = rows
                    .iter()
                    .position(|row| row["id"] == "folder-prod")
                    .expect("prod row");
                let moved_index = rows
                    .iter()
                    .position(|row| row["id"] == "saved-one")
                    .expect("moved row");
                assert!(moved_index > prod_index);
                assert_eq!(rows[moved_index]["depth"], 2);
                assert!(runtime
                    .config_document
                    .find_folder("folder-prod")
                    .expect("prod")
                    .sessions
                    .iter()
                    .any(|session| session.id == "saved-one"));
                assert!(runtime
                    .config_document
                    .find_folder("saved-sessions")
                    .expect("root")
                    .sessions
                    .iter()
                    .all(|session| session.id != "saved-one"));

                // `null` means the Saved Sessions root.
                let back = dispatch(
                    &mut runtime,
                    "move_saved_session_to_folder",
                    json!(["saved-one", null]),
                )
                .expect("move back to root");
                let rows = back["session_tree_rows"].as_array().expect("tree rows");
                let one = rows
                    .iter()
                    .find(|row| row["id"] == "saved-one")
                    .expect("moved back row");
                assert_eq!(one["depth"], 1);
                assert!(runtime
                    .config_document
                    .find_folder("saved-sessions")
                    .expect("root")
                    .sessions
                    .iter()
                    .any(|session| session.id == "saved-one"));

                // The explicit built-in root id targets the same folder.
                let explicit_root = dispatch(
                    &mut runtime,
                    "move_saved_session_to_folder",
                    json!(["saved-db", "saved-sessions"]),
                )
                .expect("explicit root id");
                let rows = explicit_root["session_tree_rows"]
                    .as_array()
                    .expect("tree rows");
                assert_eq!(
                    rows.iter()
                        .find(|row| row["id"] == "saved-db")
                        .expect("db row")["depth"],
                    1
                );

                let missing_folder = dispatch(
                    &mut runtime,
                    "move_saved_session_to_folder",
                    json!(["saved-db", "folder-missing"]),
                );
                assert!(
                    missing_folder.is_err(),
                    "missing target must be an honest error"
                );
                let missing_session = dispatch(
                    &mut runtime,
                    "move_saved_session_to_folder",
                    json!(["saved-missing", "folder-prod"]),
                );
                assert!(
                    missing_session.is_err(),
                    "missing session must be an honest error"
                );
                assert!(runtime
                    .config_document
                    .find_folder("folder-prod")
                    .expect("prod")
                    .sessions
                    .is_empty());

                // A fresh runtime reloads the persisted tree.
                let reloaded = AppRuntime::new_with_keychain(temp.path().to_path_buf(), None)
                    .expect("runtime reload");
                let rows = reloaded.projection().session_tree_rows;
                assert!(rows
                    .iter()
                    .any(|row| row.id == "saved-db" && row.depth == 1));
                assert!(rows
                    .iter()
                    .any(|row| row.id == "saved-one" && row.depth == 1));
            })
            .expect("spawn test thread")
            .join()
            .expect("join test thread");
    }

    /// B5: the `ui_language` / `set_ui_language` dispatch arms are
    /// Host-authoritative — they normalize and persist the preference, project
    /// it as `settings_language_text`, and a reopened runtime reads the
    /// persisted value back. The Shell keeps no language state of its own.
    #[test]
    fn language_dispatch_normalizes_persists_and_reopens() {
        use yshell_config::ConfigStore;
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(|| {
                let temp = TempDir::new().expect("tempdir");
                let mut runtime = AppRuntime::new_with_keychain(temp.path().to_path_buf(), None)
                    .expect("runtime");
                assert_eq!(
                    dispatch(&mut runtime, "ui_language", json!([])).expect("ui_language"),
                    json!("system")
                );
                let en = dispatch(&mut runtime, "set_ui_language", json!(["en-US"]))
                    .expect("set en-US dispatch");
                assert_eq!(en["settings_language_text"], json!("en-US"));
                assert_eq!(
                    dispatch(&mut runtime, "ui_language", json!([])).expect("ui_language"),
                    json!("en-US")
                );
                // Host normalizer aliases: `zh-hans` -> `zh-CN`, unknown -> `system`.
                let zh = dispatch(&mut runtime, "set_ui_language", json!(["zh-hans"]))
                    .expect("set zh-hans dispatch");
                assert_eq!(zh["settings_language_text"], json!("zh-CN"));
                let stored = ConfigStore::new(temp.path())
                    .load_or_recover()
                    .expect("reload config")
                    .document
                    .ui
                    .language;
                assert_eq!(stored, "zh-CN");
                let sys = dispatch(&mut runtime, "set_ui_language", json!(["de-DE"]))
                    .expect("set unknown dispatch");
                assert_eq!(sys["settings_language_text"], json!("system"));

                // Reopen from the same config directory: persisted `system`.
                drop(runtime);
                let mut reopened = AppRuntime::new_with_keychain(temp.path().to_path_buf(), None)
                    .expect("reopen runtime");
                assert_eq!(
                    dispatch(&mut reopened, "ui_language", json!([])).expect("ui_language"),
                    json!("system")
                );
                // A rejected argument (non-string) fails before mutating state.
                let rejected = dispatch(&mut reopened, "set_ui_language", json!([42]));
                assert!(rejected.is_err(), "non-string language must be rejected");
                assert_eq!(
                    dispatch(&mut reopened, "ui_language", json!([])).expect("ui_language"),
                    json!("system")
                );
            })
            .expect("spawn test thread")
            .join()
            .expect("join test thread");
    }

    #[test]
    fn keymap_dispatch_arms_project_and_reset_overrides() {
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(|| {
                let temp = TempDir::new().expect("tempdir");
                let mut runtime = AppRuntime::new_with_keychain(temp.path().to_path_buf(), None)
                    .expect("runtime");
                let set = dispatch(
                    &mut runtime,
                    "set_keymap_binding",
                    json!(["find.open@app", "ctrl-alt-shift-f"]),
                )
                .expect("set_keymap_binding dispatch");
                assert_eq!(
                    set["keymap_overrides"]["find.open@app"],
                    json!("ctrl-alt-shift-f")
                );
                // Empty chord is an explicit clear, projected as "".
                let clear = dispatch(
                    &mut runtime,
                    "set_keymap_binding",
                    json!(["find.open@window", ""]),
                )
                .expect("clear binding dispatch");
                assert_eq!(clear["keymap_overrides"]["find.open@window"], json!(""));

                let reset_one = dispatch(
                    &mut runtime,
                    "reset_keymap_binding",
                    json!(["find.open@app"]),
                )
                .expect("reset_keymap_binding dispatch");
                assert!(reset_one["keymap_overrides"].get("find.open@app").is_none());
                assert_eq!(
                    reset_one["keymap_overrides"]["find.open@window"],
                    json!(""),
                    "one reset keeps other overrides"
                );

                let reset_all = dispatch(&mut runtime, "reset_keymap_bindings", json!([]))
                    .expect("reset_keymap_bindings dispatch");
                assert_eq!(reset_all["keymap_overrides"], json!({}));
                assert!(runtime.config_document.ui.keymap.is_empty());

                // Strict argument shapes: invalid id/chord or missing args are
                // honest errors and never mutate the stored map.
                assert!(dispatch(
                    &mut runtime,
                    "set_keymap_binding",
                    json!(["bad id", "ctrl-f"])
                )
                .is_err());
                assert!(dispatch(
                    &mut runtime,
                    "set_keymap_binding",
                    json!(["find.open@app", "ctrl shift f"])
                )
                .is_err());
                assert!(dispatch(&mut runtime, "set_keymap_binding", json!(["only-id"])).is_err());
                assert!(dispatch(&mut runtime, "reset_keymap_binding", json!([7])).is_err());
                assert!(runtime.config_document.ui.keymap.is_empty());
            })
            .expect("spawn test thread")
            .join()
            .expect("join test thread");
    }

    /// Stage E / E6: Quick Command group methods are Host-authoritative through
    /// the real ui_call table (exact arg shapes), persist to config.toml and
    /// report honest status kinds.
    #[test]
    fn quick_command_group_dispatch_arms_are_host_authoritative() {
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(|| {
                let temp = TempDir::new().expect("tempdir");
                let mut runtime = AppRuntime::new_with_keychain(temp.path().to_path_buf(), None)
                    .expect("runtime");

                let opened = dispatch(&mut runtime, "open_quick_command_group_editor", json!([]))
                    .expect("open group editor");
                assert_eq!(opened["quick_command_group_editor_visible"], json!(true));
                let typed = dispatch(
                    &mut runtime,
                    "update_quick_command_group_editor_field",
                    json!(["name", "Docker"]),
                )
                .expect("update group editor");
                assert_eq!(
                    typed["quick_command_group_editor_name_text"],
                    json!("Docker")
                );
                let saved = dispatch(
                    &mut runtime,
                    "save_quick_command_group",
                    json!(["", "Docker"]),
                )
                .expect("save group");
                assert_eq!(saved["status_kind"], json!("quick-command-group-saved"));
                assert_eq!(saved["quick_command_group_count"], json!(1));
                let gid = saved["quick_command_groups"][0]["id"]
                    .as_str()
                    .expect("group id")
                    .to_owned();
                assert!(gid.starts_with("quick-command-group-"));

                // Add a command seeded into the group, then move it out/in via
                // the picker + direct Host move.
                let opened = dispatch(
                    &mut runtime,
                    "open_quick_command_editor_in_group",
                    json!([gid]),
                )
                .expect("open editor in group");
                assert_eq!(opened["quick_command_editor_visible"], json!(true));
                let saved = dispatch(
                    &mut runtime,
                    "save_quick_command",
                    json!(["", "List containers", "docker ps -a"]),
                )
                .expect("save grouped command");
                assert_eq!(saved["quick_command_rows"][0]["group_id"], json!(gid));
                let row_id = saved["quick_command_rows"][0]["id"]
                    .as_str()
                    .expect("row id")
                    .to_owned();

                let picker = dispatch(
                    &mut runtime,
                    "open_quick_command_move_picker",
                    json!([row_id]),
                )
                .expect("open move picker");
                assert_eq!(picker["quick_command_move_visible"], json!(true));
                assert_eq!(
                    picker["quick_command_move_label_text"],
                    json!("List containers")
                );
                let moved = dispatch(&mut runtime, "quick_command_move_confirm", json!([""]))
                    .expect("move to ungrouped");
                assert_eq!(
                    moved["status_kind"],
                    json!("quick-command-moved-to-ungrouped")
                );
                assert_eq!(moved["quick_command_rows"][0]["group_id"], json!(""));
                let moved = dispatch(
                    &mut runtime,
                    "move_quick_command_to_group",
                    json!([row_id, gid]),
                )
                .expect("move to group");
                assert_eq!(moved["status_kind"], json!("quick-command-moved-to-group"));
                assert_eq!(moved["status_param_2"], json!("Docker"));
                assert_eq!(moved["quick_command_rows"][0]["group_id"], json!(gid));

                // Rename + reorder through the dispatch table.
                let edited = dispatch(&mut runtime, "edit_quick_command_group", json!([gid]))
                    .expect("edit group");
                assert_eq!(
                    edited["quick_command_group_editor_name_text"],
                    json!("Docker")
                );
                let renamed = dispatch(
                    &mut runtime,
                    "save_quick_command_group",
                    json!([gid, "Containers"]),
                )
                .expect("rename group");
                assert_eq!(renamed["status_kind"], json!("quick-command-group-updated"));
                assert_eq!(
                    renamed["quick_command_groups"][0]["name"],
                    json!("Containers")
                );
                let reordered = dispatch(&mut runtime, "move_quick_command_group", json!([gid, 1]))
                    .expect("reorder group (clamped)");
                assert_eq!(
                    reordered["quick_command_groups"][0]["name"],
                    json!("Containers")
                );

                // Group delete keeps the command, moves it to Ungrouped.
                let requested = dispatch(
                    &mut runtime,
                    "quick_command_group_request_delete",
                    json!([gid]),
                )
                .expect("request group delete");
                assert_eq!(requested["quick_command_group_delete_visible"], json!(true));
                assert_eq!(
                    requested["quick_command_group_delete_command_count"],
                    json!(1)
                );
                let canceled =
                    dispatch(&mut runtime, "quick_command_group_cancel_delete", json!([]))
                        .expect("cancel group delete");
                assert_eq!(canceled["quick_command_group_delete_visible"], json!(false));
                let _ = dispatch(
                    &mut runtime,
                    "quick_command_group_request_delete",
                    json!([gid]),
                )
                .expect("request group delete again");
                let deleted = dispatch(
                    &mut runtime,
                    "quick_command_group_confirm_delete",
                    json!([]),
                )
                .expect("confirm group delete");
                assert_eq!(deleted["status_kind"], json!("quick-command-group-deleted"));
                assert_eq!(deleted["quick_command_group_count"], json!(0));
                assert_eq!(deleted["quick_command_count"], json!(1));
                assert_eq!(deleted["quick_command_rows"][0]["group_id"], json!(""));

                // Persisted on disk with the real TOML shape.
                let raw =
                    std::fs::read_to_string(temp.path().join("config.toml")).expect("config.toml");
                assert!(raw.contains("[[quick_commands]]"), "{raw}");
                assert!(raw.contains("docker ps -a"), "{raw}");
                assert!(!raw.contains("[[quick_command_groups]]"), "{raw}");
                // Unknown ids are honest.
                let missing = dispatch(
                    &mut runtime,
                    "edit_quick_command_group",
                    json!(["quick-command-group-missing"]),
                )
                .expect("missing group dispatch");
                assert_eq!(missing["status_kind"], json!("quick-command-group-missing"));
                // Wrong argument types fail before mutating state.
                assert!(
                    dispatch(&mut runtime, "save_quick_command_group", json!([42, "Bad"])).is_err()
                );
            })
            .expect("spawn test thread")
            .join()
            .expect("join test thread");
    }

    /// Stage E / E6: the GPUI File > New Local Terminal / Ctrl+Shift+T path calls
    /// this Host method. It must open a real local PTY tab through the same
    /// session pipeline as SSH tabs (no Shell-side fake PTY): a local shell is
    /// spawned, a real session runtime is attached and the projection reports a
    /// connected terminal with live terminal frames.
    #[test]
    fn open_local_terminal_dispatch_spawns_a_real_local_shell_tab() {
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(|| {
                let temp = TempDir::new().expect("tempdir");
                let mut runtime = AppRuntime::new_with_keychain(temp.path().to_path_buf(), None)
                    .expect("runtime");
                runtime.register_window(0);
                let projection = dispatch(&mut runtime, "open_local_terminal", json!([]))
                    .expect("open_local_terminal dispatch");
                assert_eq!(
                    projection["tab_count"],
                    json!(1),
                    "local terminal must open exactly one tab: {}",
                    projection["status_text"]
                );
                assert_eq!(projection["has_active_session"], json!(true));
                assert_eq!(projection["tabs"][0]["connected"], json!(true));
                assert_eq!(projection["status_kind"], json!("session-connected"));
                assert_ne!(
                    projection["status_kind"],
                    json!("local-terminal-start-failed")
                );
                let target = projection["status_connection_target_text"]
                    .as_str()
                    .expect("target text");
                assert!(!target.is_empty(), "local shell name must be projected");
                assert_ne!(projection["tabs"][0]["title"], json!("New Tab"));
                assert!(projection["active_tab_id"]
                    .as_str()
                    .is_some_and(|id| id.starts_with("tab-")));
                assert!(
                    runtime.sessions.values().any(|session| session.is_local()),
                    "the new tab must be backed by a real local SessionRuntime"
                );
                // The Host reports live terminal projection for the local tab:
                // a connected terminal body exists (first prompt / welcome).
                assert_eq!(projection["terminal_title_has_session"], json!(true));
                assert_eq!(projection["active_tab_mode_text"], json!("terminal"));
                // Dropping the runtime releases the local shell; tabs disappear
                // from a fresh runtime on the same config dir.
                drop(runtime);
                let reopened = AppRuntime::new_with_keychain(temp.path().to_path_buf(), None)
                    .expect("reopened runtime");
                let reopened_projection = reopened.projection();
                assert_eq!(reopened_projection.tab_count, 0);
                assert!(reopened.sessions.is_empty());
            })
            .expect("spawn test thread")
            .join()
            .expect("join test thread");
    }

    /// Serial advanced UiCall arms exist and behave honestly without a live
    /// serial session: the newline selector validates its argument, nothing is
    /// sent, and the serial advanced projection stays hidden.
    #[test]
    fn serial_advanced_arms_validate_arguments_and_stay_hidden_without_serial() {
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(|| {
                let temp = TempDir::new().expect("tempdir");
                let mut runtime = AppRuntime::new_with_keychain(temp.path().to_path_buf(), None)
                    .expect("runtime");
                let projection =
                    dispatch(&mut runtime, "serial_set_hex_send_newline", json!(["lf"]))
                        .expect("newline dispatch without serial");
                assert_eq!(projection["serial_advanced_visible"], json!(false));
                assert_eq!(projection["serial_hex_send_newline_id"], json!("cr"));
                assert!(dispatch(&mut runtime, "serial_set_hex_send_newline", json!([])).is_err());
                assert!(dispatch(&mut runtime, "serial_set_hex_send_newline", json!([1])).is_err());

                for (method, args) in [
                    ("serial_hex_toggle", json!([])),
                    ("serial_hex_clear", json!([])),
                    ("serial_hex_send", json!(["48 65"])),
                    ("serial_hex_send", json!(["zz"])),
                    ("serial_set_dtr", json!([false])),
                    ("serial_set_rts", json!([true])),
                    ("serial_send_break", json!([])),
                ] {
                    let projection = dispatch(&mut runtime, method, args)
                        .expect("serial advanced arm without serial");
                    assert_eq!(projection["serial_advanced_visible"], json!(false));
                    assert_eq!(projection["serial_hex_text"], json!(""));
                    assert_eq!(projection["serial_advanced_error_text"], json!(""));
                }
                // Bool arms still require a JSON bool, not a string placeholder.
                assert!(dispatch(&mut runtime, "serial_set_dtr", json!(["true"])).is_err());
                assert!(dispatch(&mut runtime, "serial_hex_send", json!([])).is_err());
            })
            .expect("spawn test thread")
            .join()
            .expect("join test thread");
    }

    /// MCP same-conversation grant + consent timeout settings: decimal text /
    /// bool arguments are parsed, persisted on the Host and returned in both
    /// the active MCP fields and the Settings mirrors.
    #[test]
    fn mcp_grant_and_consent_timeout_arms_persist_and_project() {
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(|| {
                let temp = TempDir::new().expect("tempdir");
                let mut runtime = AppRuntime::new_with_keychain(temp.path().to_path_buf(), None)
                    .expect("runtime");
                let baseline =
                    dispatch(&mut runtime, "projection", json!([])).expect("baseline projection");
                assert_eq!(baseline["mcp_control_grant_minutes"], json!(60));
                assert_eq!(baseline["mcp_consent_timeout_secs"], json!(60));
                assert_eq!(baseline["mcp_consent_timeout_allow"], json!(false));
                assert_eq!(baseline["mcp_controlling"], json!(false));
                assert_eq!(baseline["mcp_consent_visible"], json!(false));
                assert_eq!(baseline["mcp_controlling_agent_name"], json!(""));
                assert_eq!(baseline["mcp_controlling_agent_icon"], json!(""));
                assert_eq!(baseline["mcp_consent_agent_name"], json!(""));
                assert_eq!(baseline["mcp_consent_agent_icon"], json!(""));
                assert_eq!(baseline["mcp_consent_target_title"], json!(""));
                assert_eq!(baseline["mcp_consent_target_detail"], json!(""));
                assert_eq!(baseline["mcp_consent_kind"], json!(""));
                assert_eq!(
                    baseline["settings_mcp_control_grant_minutes_text"],
                    json!("60")
                );
                assert_eq!(
                    baseline["settings_mcp_consent_timeout_secs_text"],
                    json!("60")
                );
                assert_eq!(baseline["settings_mcp_consent_timeout_allow"], json!(false));

                let granted = dispatch(
                    &mut runtime,
                    "update_mcp_control_grant_minutes",
                    json!(["15"]),
                )
                .expect("update_mcp_control_grant_minutes");
                assert_eq!(granted["mcp_control_grant_minutes"], json!(15));
                assert_eq!(
                    granted["settings_mcp_control_grant_minutes_text"],
                    json!("15")
                );
                assert_eq!(runtime.config_document.ui.mcp_control_grant_minutes, 15);

                let timeout = dispatch(
                    &mut runtime,
                    "update_mcp_consent_timeout_secs",
                    json!(["30"]),
                )
                .expect("update_mcp_consent_timeout_secs");
                assert_eq!(timeout["mcp_consent_timeout_secs"], json!(30));
                assert_eq!(
                    timeout["settings_mcp_consent_timeout_secs_text"],
                    json!("30")
                );
                assert_eq!(runtime.config_document.ui.mcp_consent_timeout_secs, 30);

                let allow = dispatch(&mut runtime, "set_mcp_consent_timeout_allow", json!([true]))
                    .expect("set_mcp_consent_timeout_allow");
                assert_eq!(allow["mcp_consent_timeout_allow"], json!(true));
                assert_eq!(allow["settings_mcp_consent_timeout_allow"], json!(true));
                assert!(runtime.config_document.ui.mcp_consent_timeout_allow);

                // Non-decimal text / non-bool arguments are rejected.
                assert!(dispatch(
                    &mut runtime,
                    "update_mcp_control_grant_minutes",
                    json!(["abc"])
                )
                .is_err());
                assert!(
                    dispatch(&mut runtime, "update_mcp_control_grant_minutes", json!([])).is_err()
                );
                assert!(dispatch(
                    &mut runtime,
                    "update_mcp_consent_timeout_secs",
                    json!(["-1"])
                )
                .is_err());
                assert!(dispatch(
                    &mut runtime,
                    "set_mcp_consent_timeout_allow",
                    json!(["true"])
                )
                .is_err());
            })
            .expect("spawn test thread")
            .join()
            .expect("join test thread");
    }
}
