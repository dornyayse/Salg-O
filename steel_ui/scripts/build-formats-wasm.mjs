// Builds `steel_formats` to WebAssembly for the page (`steel_formats_wasm`), into
// `src/wasm/steel_formats.wasm`, and records the hash of the Rust it came from beside it.
//
// Run by hand when a format changes — it needs `rustup target add wasm32-unknown-unknown`
// — and the result is committed, so no build of the frontend needs a Rust toolchain.
// `check:formats-wasm` is what notices a format changed without this being run.
import { execFileSync } from "node:child_process";
import { copyFileSync, writeFileSync } from "node:fs";
import path from "node:path";

import { root, sourcesHash } from "./formats-wasm-sources.mjs";

const target = process.env.CARGO_TARGET_DIR ?? path.join(root, "target");
execFileSync(
  "cargo",
  ["build", "--release", "--target", "wasm32-unknown-unknown", "-p", "steel_formats_wasm"],
  {
    cwd: root,
    stdio: "inherit",
    env: {
      ...process.env,
      // Small rather than fast: it decodes one card at a time, and it is downloaded.
      CARGO_PROFILE_RELEASE_OPT_LEVEL: "z",
      CARGO_PROFILE_RELEASE_LTO: "true",
      CARGO_PROFILE_RELEASE_CODEGEN_UNITS: "1",
      CARGO_PROFILE_RELEASE_STRIP: "true",
      CARGO_PROFILE_RELEASE_PANIC: "abort",
    },
  },
);
const out = path.join(root, "steel_ui", "src", "wasm");
copyFileSync(path.join(target, "wasm32-unknown-unknown", "release", "steel_formats_wasm.wasm"), path.join(out, "steel_formats.wasm"));
writeFileSync(path.join(out, "steel_formats.sources.sha256"), `${sourcesHash()}\n`);
console.log("built src/wasm/steel_formats.wasm");
