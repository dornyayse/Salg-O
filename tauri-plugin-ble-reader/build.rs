// The command list is deliberately empty: nothing here is callable from the frontend.
//
// A Tauri plugin's `COMMANDS` are the ones the webview may `invoke`, and each one generates
// a permission that has to be granted in a capability file. These commands are called by
// the Rust side only — `steel_event`'s station host asks for a descriptor, having already
// checked who is asking through the ordinary event authorization. Listing them here would
// publish a second way in, reachable from any page the app happens to be showing and
// governed by a different permission system.
//
// `run_mobile_plugin` does not go through that list, so the Kotlin side is reachable from
// Rust regardless.
const COMMANDS: &[&str] = &[];

fn main() {
    tauri_plugin::Builder::new(COMMANDS).android_path("android").build();
}
