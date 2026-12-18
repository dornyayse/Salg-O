# steel_app

The Steel desktop application — a [Tauri v2](https://tauri.app) shell whose
window loads the [`steel_ui`](../steel_ui) frontend. Rust commands are exposed to
the frontend via `tauri::generate_handler!` (see `src/lib.rs`).

## Layout

```
steel_app/
├── src/lib.rs          app logic + #[tauri::command]s (greet, …)
├── src/main.rs         thin launcher -> steel_app_lib::run()
├── build.rs            tauri_build::build()
├── tauri.conf.json     window + points at ../steel_ui (dev server / dist)
├── capabilities/       window permission capabilities
└── icons/icon.png      placeholder — replace with `cargo tauri icon <logo>`
```

`tauri.conf.json` wires the frontend:
- `beforeDevCommand` / `devUrl` → `npm run dev` on `:5174`
- `beforeBuildCommand` / `frontendDist` → `npm run build:spa`, `../steel_ui/dist/client`

Both hooks run **in the frontend directory** — the one `frontendDist` points into, so
`steel_ui` — not at the repo root. They used to carry `--prefix steel_ui`, which npm
resolved against that directory and turned into `steel_ui/steel_ui`; the build failed
before compiling anything.

## Prerequisites

- Rust + the Tauri v2 system dependencies for your OS (on Linux: `pkg-config`,
  `libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, `libsoup-3.0-dev`, `librsvg2-dev`,
  `libdbus-1-dev`). See <https://tauri.app/start/prerequisites/>.
- Node + npm (for the frontend).
- The Tauri CLI: `cargo install tauri-cli --version '^2'` (then `cargo tauri …`)
  or `npm i -g @tauri-apps/cli`.

## Run

```bash
# Dev (boots the Vite dev server + the native window):
cargo tauri dev

# Release bundle:
cargo tauri build
```

The application is **driven through its own window**, never by opening the page it serves
on `http://localhost:1421` in a browser — that is the venue surface, and it has no Tauri
IPC, no popup rule and the opposite answer from `surfaceKind()`. How to attach to the
webview (and how to run the pair without the Tauri CLI) is in
[`docs/TESTING_THE_APP.md`](../docs/TESTING_THE_APP.md).

> This crate is intentionally **excluded from the workspace default members**
> (see the root `Cargo.toml`): it needs GUI system libraries and the built
> frontend, so plain `cargo build`/`test` skip it and the libraries stay buildable
> on headless machines. Build it explicitly with the Tauri CLI or `-p steel_app`.

Generate real app icons before shipping:

```bash
cargo tauri icon path/to/logo.png
```
