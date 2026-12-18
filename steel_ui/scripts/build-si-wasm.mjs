// Builds `steel_si`'s card decoder and Reader BT protocol to WebAssembly for the page
// (`steel_si_wasm`), into `src/wasm/steel_si.wasm` and `steel_si_reader_bt.wasm`, and records the hash of the Rust it came from beside it.
//
// Run by hand when the decoder changes — it needs `rustup target add wasm32-unknown-unknown`
// — and the result is committed, so no build of the frontend needs a Rust toolchain.
// `check:si-wasm` is what notices a decoder changed without this being run.
import { execFileSync } from "node:child_process";
import { copyFileSync, writeFileSync } from "node:fs";
import path from "node:path";

import { root, sourcesHash } from "./si-wasm-sources.mjs";

const target = process.env.CARGO_TARGET_DIR ?? path.join(root, "target");
const out = path.join(root, "steel_ui", "src", "wasm");

// Two files from one crate: the card decoder every station page loads, and the Reader BT's
// protocol, fetched only when somebody connects one.
for (const [feature, file] of [
  ["card", "steel_si.wasm"],
  ["reader_bt", "steel_si_reader_bt.wasm"],
  ["station", "steel_si_station.wasm"],
]) {
  execFileSync(
    "cargo",
    [
      "build", "--release", "--target", "wasm32-unknown-unknown", "-p", "steel_si_wasm",
      "--no-default-features", "--features", feature,
    ],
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
  copyFileSync(path.join(target, "wasm32-unknown-unknown", "release", "steel_si_wasm.wasm"), path.join(out, file));
  console.log(`built src/wasm/${file}`);
}
writeFileSync(path.join(out, "steel_si.sources.sha256"), `${sourcesHash()}\n`);
