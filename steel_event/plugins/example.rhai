// Example steel_event plugin.
//
// A plugin is a Rhai script that defines one or more hook functions. The host calls
// them when the matching domain event happens. Scripts are sandboxed: the only host
// capability exposed is `log(msg)`.
//
// Load it with:
//     let mut host = PluginHost::new();
//     host.load_file("steel_event/plugins/example.rhai")?;
//     let store = EventStore::with_plugins(core, host);
//
// Fired right after a new event is committed. `event` is a map: { id, name, slug }.
fn on_event_created(event) {
    log(`[example] new event "${event.name}" — slug=${event.slug}, id=${event.id}`);

    // Plugins are ordinary Rhai: branch, compute, build strings, etc.
    if event.name.contains("Champ") {
        log("[example] looks like a championship event!");
    }
}
