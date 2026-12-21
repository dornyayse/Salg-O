/// The application's own commands have to be declared here, not only in
/// `generate_handler!`.
///
/// Tauri's access-control list covers the app's commands as well as its plugins', and a
/// page it classes as **remote** may call only what a capability grants. This window is
/// remote — it moves itself onto `http://localhost:1421` so Firebase will accept the
/// origin (`steel_ui/src/auth/appOrigin.ts`) — so every command it invokes needs a
/// permission, and a command with no permission is refused with *"not allowed. Plugin not
/// found"*, which reads like the command is missing rather than ungranted.
///
/// Naming them here makes `tauri-build` autogenerate an `allow-$command` permission for
/// each, which `capabilities/default.json` then grants. Adding a `#[tauri::command]`
/// means adding it in three places — here, the handler, and the capability — and missing
/// this one is silent until somebody presses the button.
fn main() {
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(
        tauri_build::AppManifest::new().commands(&[
            "set_cloud_token",
            "write_demo_punches",
            "list_printers",
            "print_bytes",
            "scan_ble_printers",
            "forget_ble_printer",
            "keep_running_status",
            "keep_running_allow_notifications",
            "desktop_sign_in_cloud",
            "play_update_check",
            "play_update_start",
            "play_update_complete",
            "update_channel_check",
            "update_channel_install",
            "log_upload_state",
            "log_upload_set",
            "network_throttle_state",
            "network_throttle_set",
            "network_throttle_drop",
        ]),
    ))
    .expect("failed to build the Tauri application manifest");
}
