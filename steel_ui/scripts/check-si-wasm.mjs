// The committed `src/wasm/steel_si.wasm` was built from the Rust as it is now.
//
// The page decodes cards with it, and the server with the same Rust natively: a decoder fixed
// in Rust and not rebuilt here would leave the browser reading cards the old way, quietly. The
// build records a hash of its sources; this recomputes it. No toolchain needed.
import { existsSync, readFileSync } from "node:fs";
import path from "node:path";

import { root, sourcesHash } from "./si-wasm-sources.mjs";

const out = path.join(root, "steel_ui", "src", "wasm");
const recorded = existsSync(path.join(out, "steel_si.sources.sha256"))
  ? readFileSync(path.join(out, "steel_si.sources.sha256"), "utf8").trim()
  : "";
if (["steel_si.wasm", "steel_si_reader_bt.wasm", "steel_si_station.wasm"].some((f) => !existsSync(path.join(out, f))) || recorded !== sourcesHash()) {
  console.error("FAIL src/wasm/steel_si.wasm is not built from the current card decoder");
  console.error("     run: npm run build:si-wasm (needs rustup target add wasm32-unknown-unknown)");
  process.exit(1);
}
console.log("OK   the browser's card decoder is built from the current Rust");

// And it decodes: an SI10 with three punches, asked as the page asks it.
const { instance } = await WebAssembly.instantiate(readFileSync(path.join(out, "steel_si.wasm")), {});
const wasm = instance.exports;
const ask = (request) => {
  const input = new TextEncoder().encode(JSON.stringify(request));
  const at = wasm.alloc(input.length);
  new Uint8Array(wasm.memory.buffer, at, input.length).set(input);
  const packed = wasm.next_step_json(at, input.length);
  wasm.dealloc(at, input.length);
  const [p, n] = [Number(packed >> 32n), Number(packed & 0xffffffffn)];
  const text = new TextDecoder().decode(new Uint8Array(wasm.memory.buffer, p, n));
  wasm.dealloc(p, n);
  return JSON.parse(text);
};
const hex = (bytes) => Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
const block0 = new Uint8Array(128).fill(0xee);
block0[22] = 3;
block0.set([0x0f, 0x79, 0xc5, 0x7b], 24);
block0.set([0, 0, 0x10, 0], 8);
block0.set([0, 0, 0x20, 0], 12);
block0.set([0, 0, 0x30, 0], 16);
const block4 = new Uint8Array(128).fill(0xee);
for (let i = 0; i < 3; i += 1) block4.set([0, 31 + i, 0x10, i], i * 4);
const request = { family: "si8", number: 7980411, blocks: [] };
const steps = [JSON.stringify(ask(request))];
request.blocks.push({ block: 0, data: hex(block0) });
steps.push(JSON.stringify(ask(request)));
request.blocks.push({ block: 4, data: hex(block4) });
const last = ask(request);
const codes = last.card?.punches?.map((p) => p.code).join(",");
if (steps[0] !== '{"need":[0]}' || steps[1] !== '{"need":[4]}' || last.card?.number !== 7980411 || codes !== "31,32,33") {
  console.error("FAIL the WebAssembly decoder does not read an SI10 as the machine does", steps, JSON.stringify(last));
  process.exit(1);
}
console.log("OK   and it reads an SI10 block by block, as the machine's reader does");

// The Reader BT file answers too, and the card file carries nothing of it.
{
  const { instance } = await WebAssembly.instantiate(readFileSync(path.join(out, "steel_si_reader_bt.wasm")), {});
  const bt = instance.exports;
  if (typeof bt.reader_bt_json !== "function" || "reader_bt_json" in wasm) {
    console.error("FAIL the Reader BT protocol is not in its own WebAssembly file");
    process.exit(1);
  }
  const input = new TextEncoder().encode(JSON.stringify({ op: "gatt" }));
  const at = bt.alloc(input.length);
  new Uint8Array(bt.memory.buffer, at, input.length).set(input);
  const packed = bt.reader_bt_json(at, input.length);
  const text = new TextDecoder().decode(new Uint8Array(bt.memory.buffer, Number(packed >> 32n), Number(packed & 0xffffffffn)));
  if (!JSON.parse(text).scan_for) {
    console.error("FAIL the Reader BT WebAssembly does not answer", text);
    process.exit(1);
  }
  console.log("OK   and the Reader BT's protocol is its own file, and answers");
}

// And the cable station's file: it describes a station from its system data.
{
  const { instance } = await WebAssembly.instantiate(readFileSync(path.join(out, "steel_si_station.wasm")), {});
  const st = instance.exports;
  const m = new Uint8Array(128);
  m.set([0x36, 0x35, 0x37], 5);
  m[4] = 0x30;
  m[11] = 145;
  m[12] = 152;
  m[113] = 5;
  m[116] = 5;
  const input = new TextEncoder().encode(JSON.stringify({ op: "describe", memory: Array.from(m, (b) => b.toString(16).padStart(2, "0")).join("") }));
  const at = st.alloc(input.length);
  new Uint8Array(st.memory.buffer, at, input.length).set(input);
  const packed = st.station_json(at, input.length);
  const text = new TextDecoder().decode(new Uint8Array(st.memory.buffer, Number(packed >> 32n), Number(packed & 0xffffffffn)));
  if (JSON.parse(text).station?.product !== "BSM8") {
    console.error("FAIL the cable station's WebAssembly does not describe a BSM8", text);
    process.exit(1);
  }
  console.log("OK   and the cable station's file describes a station");
}
