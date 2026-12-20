//! Who may do what from another device ("Manage this PC").
//!
//! A paired device can chat, read status and do what phones could already do before 0.6: start and stop the AI
//! and start, pause or cancel model downloads (`DEVICE_COMMANDS`; an accepted decision, not reopened here).
//! What is new in 0.6 or clearly the owner's business (`ADMIN_COMMANDS`: settings, deleting models, updating or
//! rolling back Basalt, the device list, speed measurements) is refused unless the owner ticked "Can manage this
//! PC" for that device, on the PC. Some things never leave the PC at all (`HOST_ONLY_COMMANDS`), whoever asks,
//! including the "Can manage this PC" mark itself. The host checks this before a command reaches the app (see
//! `remote.rs`), so a screen or a new command cannot skip it.

use crate::error::ApiError;

/// Changes to the PC. Allowed only for devices the owner marked "Can manage this PC" (off by default).
pub const ADMIN_COMMANDS: &[&str] = &[
    // settings
    "save_settings",
    // models: delete
    "delete_model",
    // the AI engine: update, roll back
    "check_basalt_update",
    "update_basalt",
    "rollback_basalt",
    // the list of paired devices
    "list_devices",
    "remove_device",
    // speed measurement
    "start_bench",
    "cancel_bench",
];

/// Never allowed from another device, not even one that can manage the PC: these only work on the PC itself
/// (or through the owner's local `onyx` command).
pub const HOST_ONLY_COMMANDS: &[&str] = &[
    "set_device_manage",
    "set_sharing",
    "set_devices_cloud",
    "start_pairing",
    "set_role",
    "set_locations",
    "save_tool_settings",
    // P42: which folder Python may read in a chat is chosen on the PC.
    "set_sandbox_folder",
    "save_answer_format",
    "save_power_settings",
    "connect_provider",
    "disconnect_provider",
    "set_server_autostart",
    "set_onyx_command",
    // 0.4/0.5: connections to outside tools (MCP), the model router and the connect config are the owner's, on the PC
    "add_mcp_server",
    "remove_mcp_server",
    "confirm_mcp_server",
    "set_mcp_enabled",
    "set_mcp_tool_policy",
    "save_router",
    "write_connect_config",
];

/// Everything an ordinary paired device may ask for (chat, reading status, choosing from what is on offer, and
/// what phones could already do before 0.6: starting/stopping the AI and starting/pausing/cancelling downloads).
pub const DEVICE_COMMANDS: &[&str] = &[
    "list_projects",
    "save_project",
    "delete_project",
    "add_project_file",
    "remove_project_file",
    "list_chats",
    "get_chat",
    "save_chat",
    "delete_chat",
    "send_message",
    "stop_generation",
    "edit_message",
    "regenerate_message",
    "select_branch",
    "search_chats",
    "export_chat",
    "list_instructions",
    "save_instruction",
    "delete_instruction",
    "duplicate_instruction",
    "export_instruction",
    "import_instructions",
    "answer_tool_call",
    "pending_tool_calls",
    // P42: the screen that approved a Python card (this PC or a paired phone) runs the code and sends the result.
    "sandbox_result",
    "sandbox_input_files",
    "get_sandbox_folder",
    "get_tool_settings",
    "get_mcp_summary",
    "get_answer_format",
    "compare_message",
    "list_providers",
    "list_cloud_models",
    // P44: pictures from cloud models (paid; refused for a device unless the owner allowed cloud models)
    "list_image_models",
    "estimate_image_cost",
    "make_picture",
    "read_attachment",
    "get_server_status",
    "get_server_log",
    "start_server",
    "stop_server",
    "get_metrics",
    "list_local_models",
    "get_catalog",
    "get_router",
    "get_settings",
    "get_power_settings",
    "get_hardware_report",
    "get_memory_advice",
    "start_download",
    "pause_download",
    "cancel_download",
    "list_downloads",
    "get_fit",
    "get_pack_fits",
    "get_hf_details",
    "recommend",
];

/// What a command needs from the device that asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Need {
    /// Any paired device.
    Anyone,
    /// A device the owner marked "Can manage this PC".
    Manager,
    /// Not from another device at all.
    HostOnly,
}

/// What `command` needs. A name that is in neither list is passed on (the app answers "unknown-command").
pub fn need_for(command: &str) -> Need {
    if HOST_ONLY_COMMANDS.contains(&command) {
        Need::HostOnly
    } else if ADMIN_COMMANDS.contains(&command) {
        Need::Manager
    } else {
        Need::Anyone
    }
}

/// The answer for a device that may not manage this PC.
pub fn manage_refused() -> ApiError {
    ApiError {
        code: "manage-refused".into(),
        message: "This PC's owner hasn't allowed this device to manage it.".into(),
        fix: Some(
            "On the PC, open Settings, then Devices, and turn on \"Can manage this PC\" for this device.".into(),
        ),
        ..Default::default()
    }
}

/// The answer for a command that only works on the PC itself.
pub fn host_only_refused() -> ApiError {
    ApiError {
        code: "host-only".into(),
        message: "That can only be changed on the PC itself.".into(),
        fix: Some("Open Onyx Studio on that PC, or use the onyx command there.".into()),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lists_do_not_overlap() {
        for c in ADMIN_COMMANDS {
            assert!(
                !HOST_ONLY_COMMANDS.contains(c) && !DEVICE_COMMANDS.contains(c),
                "{c}"
            );
        }
        for c in HOST_ONLY_COMMANDS {
            assert!(!DEVICE_COMMANDS.contains(c), "{c}");
        }
    }

    #[test]
    fn needs_follow_the_lists() {
        assert_eq!(need_for("delete_model"), Need::Manager);
        assert_eq!(need_for("set_device_manage"), Need::HostOnly);
        assert_eq!(need_for("send_message"), Need::Anyone);
        assert_eq!(need_for("nothing_like_this"), Need::Anyone);
    }

    #[test]
    fn the_brief_s_admin_actions_are_all_covered() {
        for c in [
            "save_settings",
            "delete_model",
            "check_basalt_update",
            "update_basalt",
            "rollback_basalt",
            "list_devices",
            "remove_device",
            "start_bench",
            "cancel_bench",
        ] {
            assert_eq!(need_for(c), Need::Manager, "{c}");
        }
        assert_eq!(need_for("set_device_manage"), Need::HostOnly);
    }

    /// Every command a paired device could send in 0.5 (the `dispatch` arms of that release). An accepted decision:
    /// phones keep all of it in 0.6, without "Can manage this PC".
    const BEFORE_0_6: &[&str] = &[
        "list_projects", "save_project", "delete_project", "add_project_file", "remove_project_file",
        "list_chats", "get_chat", "save_chat", "delete_chat", "send_message", "stop_generation",
        "edit_message", "regenerate_message", "select_branch", "search_chats", "export_chat",
        "list_instructions", "save_instruction", "delete_instruction", "duplicate_instruction",
        "export_instruction", "import_instructions", "answer_tool_call", "get_tool_settings",
        "get_mcp_summary", "get_answer_format", "compare_message", "list_providers", "list_cloud_models",
        "get_server_status", "get_server_log", "start_server", "stop_server", "get_metrics",
        "list_local_models", "get_catalog", "get_router", "get_settings", "get_power_settings",
        "get_hardware_report", "get_memory_advice", "start_download", "pause_download", "cancel_download", "list_downloads",
        "get_fit", "get_pack_fits", "get_hf_details", "recommend",
    ];

    #[test]
    fn phones_keep_what_they_could_do_before_0_6() {
        for c in BEFORE_0_6 {
            assert_eq!(need_for(c), Need::Anyone, "{c} needed no mark before 0.6");
            assert!(DEVICE_COMMANDS.contains(c), "{c}");
        }
    }
}
