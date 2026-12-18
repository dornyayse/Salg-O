/**
 * The SPORTident Reader BT's protocol in the page: `steel_si_wasm` built with only its
 * `reader_bt` feature (`src/wasm/steel_si_reader_bt.wasm`, by `npm run build:si-wasm`) — its own
 * file, fetched the first time a page talks to a reader, so a page that only reads cards off a
 * station never downloads it. JSON in and out over the same C exports as the card decoder
 * (`lib/siCardWasm.ts`); the requests are documented in `steel_si_wasm/src/reader_bt.rs`.
 */
import wasmUrl from "@/wasm/steel_si_reader_bt.wasm?url";

interface Exports {
  memory: WebAssembly.Memory;
  alloc(len: number): number;
  dealloc(ptr: number, len: number): void;
  reader_bt_json(ptr: number, len: number): bigint;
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

/** One request — `gatt`, `encode`, `notify`, `reset` — and its answer; `null` if the module did not load. */
export async function readerBt(request: { op: string; [key: string]: unknown }): Promise<Record<string, unknown> | null> {
  const wasm = await load();
  if (!wasm) return null;
  const input = new TextEncoder().encode(JSON.stringify(request));
  const at = wasm.alloc(input.length);
  new Uint8Array(wasm.memory.buffer, at, input.length).set(input);
  const packed = wasm.reader_bt_json(at, input.length);
  wasm.dealloc(at, input.length);
  const outAt = Number(packed >> 32n);
  const outLength = Number(packed & 0xffffffffn);
  // Read before freeing, and through a fresh view: the call may have grown memory.
  const text = new TextDecoder().decode(new Uint8Array(wasm.memory.buffer, outAt, outLength));
  wasm.dealloc(outAt, outLength);
  return JSON.parse(text) as Record<string, unknown>;
}
