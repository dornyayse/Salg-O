/**
 * A station on the page's own cable (Web Serial), described and read in the page:
 * `steel_si_wasm` built with only its `station` feature (`src/wasm/steel_si_station.wasm`, by
 * `npm run build:si-wasm`) — the system data and its problems, punches the station sends by
 * itself, and its backup memory (`steel_si_wasm/src/station.rs` documents the requests). Its own
 * file, fetched when such a station connects.
 */
import wasmUrl from "@/wasm/steel_si_station.wasm?url";

interface Exports {
  memory: WebAssembly.Memory;
  alloc(len: number): number;
  dealloc(ptr: number, len: number): void;
  station_json(ptr: number, len: number): bigint;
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

/** One request — `describe`, `punch`, `backup_plan`, `backup` — and its answer; `null` if the module did not load. */
export async function stationWasm(request: { op: string; [key: string]: unknown }): Promise<Record<string, unknown> | null> {
  const wasm = await load();
  if (!wasm) return null;
  const input = new TextEncoder().encode(JSON.stringify(request));
  const at = wasm.alloc(input.length);
  new Uint8Array(wasm.memory.buffer, at, input.length).set(input);
  const packed = wasm.station_json(at, input.length);
  wasm.dealloc(at, input.length);
  const outAt = Number(packed >> 32n);
  const outLength = Number(packed & 0xffffffffn);
  // Read before freeing, and through a fresh view: the call may have grown memory.
  const text = new TextDecoder().decode(new Uint8Array(wasm.memory.buffer, outAt, outLength));
  wasm.dealloc(outAt, outLength);
  return JSON.parse(text) as Record<string, unknown>;
}
