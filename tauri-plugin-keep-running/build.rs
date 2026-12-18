// No commands for the webview: steel_app starts and stops it from Rust, when this machine
// takes a race and when it lets go, which no page should be able to fake.
const COMMANDS: &[&str] = &[];

fn main() {
    tauri_plugin::Builder::new(COMMANDS).android_path("android").build();
}
