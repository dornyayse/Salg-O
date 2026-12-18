/**
 * `steel_si`'s card decoder, in the page: `steel_si_wasm` built to WebAssembly
 * (`src/wasm/steel_si.wasm`, by `npm run build:si-wasm`). The Reader BT's protocol is a file of
 * its own (`lib/readerBtWasm.ts`), so a page that reads cards does not download it.
 *
 * Asked what to do next with a card being read off a station the page drives — the blocks
 * still needed, or the card — exactly as the machine's reader decides it, without sending the
 * card's memory anywhere. JSON in and out over three C exports, so there is no binding
 * generator to install anywhere this is built. Loaded on first use; `null` when it cannot be,
 * and the caller asks the server instead (`/api/si/card`, the same Rust).
 */
import wasmUrl from "@/wasm/steel_si.wasm?url";

interface Exports {
  memory: WebAssembly.Memory;
  alloc(len: number): number;
  dealloc(ptr: number, len: number): void;
  next_step_json(ptr: number, len: number): bigint;
}

export interface CardStep {
  need?: number[];
  card?: unknown;
  error?: string;
}

let loading: Promise<Exports | null> | null = null;

function load(): Promise<Exports | null> {
  loading ??= (async () => {
    try {
      const bytes = await (await fetch(wasmUrl)).arrayBuffer();
      const { instance } = await WebAssembly.instantiate(bytes, {});
      return instance.exports as unknown as Exports;
    } catch {
      return null;
    }
  })();
  return loading;
}

/** One JSON request to one of the module's exports, and its JSON answer. */
function call(wasm: Exports, exported: "next_step_json", request: object): unknown {
  const input = new TextEncoder().encode(JSON.stringify(request));
  const at = wasm.alloc(input.length);
  new Uint8Array(wasm.memory.buffer, at, input.length).set(input);
  const packed = wasm[exported](at, input.length);
  wasm.dealloc(at, input.length);
  const outAt = Number(packed >> 32n);
  const outLength = Number(packed & 0xffffffffn);
  // Read before freeing, and through a fresh view: the call may have grown memory.
  const text = new TextDecoder().decode(new Uint8Array(wasm.memory.buffer, outAt, outLength));
  wasm.dealloc(outAt, outLength);
  return JSON.parse(text);
}

/** The next step for a card read this far, decided in the page; `null` if the decoder did not load. */
export async function nextCardStep(request: object): Promise<CardStep | null> {
  const wasm = await load();
  return wasm ? (call(wasm, "next_step_json", request) as CardStep) : null;
}
