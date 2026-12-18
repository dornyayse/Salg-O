// The committed `src/wasm/steel_formats.wasm` was built from the formats as they are now.
//
// The page works out results with it (`docs/SYNC.md`). A stale copy cannot give a wrong answer
// — the page compares its `sources_hash` with the server's and asks the server when they differ
// — but it would quietly put every screen back on the network. No toolchain needed.
import { existsSync, readFileSync } from "node:fs";
import path from "node:path";

import { root, sourcesHash } from "./formats-wasm-sources.mjs";

const out = path.join(root, "steel_ui", "src", "wasm");
const recorded = existsSync(path.join(out, "steel_formats.sources.sha256"))
  ? readFileSync(path.join(out, "steel_formats.sources.sha256"), "utf8").trim()
  : "";
if (!existsSync(path.join(out, "steel_formats.wasm")) || recorded !== sourcesHash()) {
  console.error("FAIL src/wasm/steel_formats.wasm is not built from the current formats");
  console.error("     run: npm run build:formats-wasm (needs rustup target add wasm32-unknown-unknown)");
  process.exit(1);
}
console.log("OK   the browser's formats are built from the current Rust");

const { instance } = await WebAssembly.instantiate(readFileSync(path.join(out, "steel_formats.wasm")), {});
const wasm = instance.exports;
const unpack = (packed) => {
  const at = Number(packed >> 32n);
  const length = Number(packed & 0xffffffffn);
  const text = new TextDecoder().decode(new Uint8Array(wasm.memory.buffer, at, length));
  wasm.dealloc(at, length);
  return text;
};
const ask = (call) => {
  const input = new TextEncoder().encode(JSON.stringify(call));
  const at = wasm.alloc(input.length);
  new Uint8Array(wasm.memory.buffer, at, input.length).set(input);
  const packed = wasm.compute_json(at, input.length);
  wasm.dealloc(at, input.length);
  return JSON.parse(unpack(packed));
};
const hash = unpack(wasm.sources_hash());
const answer = ask({ format: "multiday", function: "still_out", event: { id: "e", schema: "individual" }, input: {}, data: {}, readouts: [] });
if (!/^[0-9a-f]{16}$/.test(hash) || !("ok" in answer || "error" in answer)) {
  console.error("FAIL the formats did not answer", hash, answer);
  process.exit(1);
}
console.log(`OK   and they answer (sources ${hash})`);
