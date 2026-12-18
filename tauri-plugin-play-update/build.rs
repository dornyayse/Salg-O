// No commands for the webview: steel_app's own commands call it (`play_update_*`), like the
// other plugins here.
const COMMANDS: &[&str] = &[];

fn main() {
    tauri_plugin::Builder::new(COMMANDS).android_path("android").build();
}
