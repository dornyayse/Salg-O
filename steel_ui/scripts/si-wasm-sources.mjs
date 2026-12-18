// The Rust `src/wasm/steel_si.wasm` is built from, and their hash — shared by the build
// (`build-si-wasm.mjs`) and the check (`check-si-wasm.mjs`), so the two cannot hash different
// lists.
import { createHash } from "node:crypto";
import { readdirSync, readFileSync } from "node:fs";
import path from "node:path";

export const root = path.resolve(path.dirname(new URL(import.meta.url).pathname), "..", "..");

export function sources() {
  const rs = (dir) =>
    readdirSync(path.join(root, dir))
      .filter((f) => f.endsWith(".rs"))
      .sort()
      .map((f) => path.join(dir, f));
  return [
    ...rs("steel_si/src/card"),
    ...rs("steel_si/src/reader_bt"),
    "steel_si/src/error.rs",
    ...rs("steel_si_wasm/src"),
    "steel_si_wasm/Cargo.toml",
  ];
}

export function sourcesHash() {
  const hash = createHash("sha256");
  for (const file of sources()) {
    hash.update(file);
    hash.update(readFileSync(path.join(root, file)));
  }
  return hash.digest("hex");
}
