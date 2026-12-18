// The Rust `src/wasm/steel_formats.wasm` is built from, and their hash — shared by the build
// (`build-formats-wasm.mjs`) and the check (`check-formats-wasm.mjs`).
import { createHash } from "node:crypto";
import { readdirSync, readFileSync, statSync } from "node:fs";
import path from "node:path";

export const root = path.resolve(path.dirname(new URL(import.meta.url).pathname), "..", "..");

function walk(dir) {
  return readdirSync(path.join(root, dir))
    .sort()
    .flatMap((f) => {
      const rel = path.join(dir, f);
      return statSync(path.join(root, rel)).isDirectory() ? walk(rel) : [rel];
    });
}

export function sources() {
  return [...walk("steel_formats/src"), "steel_formats/Cargo.toml", "steel_formats/build.rs", ...walk("steel_formats_wasm/src"), "steel_formats_wasm/Cargo.toml"];
}

export function sourcesHash() {
  const hash = createHash("sha256");
  for (const file of sources()) {
    hash.update(file);
    hash.update(readFileSync(path.join(root, file)));
  }
  return hash.digest("hex");
}
