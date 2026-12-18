/**
 * The formats, off the page's main thread: `steel_formats` as WebAssembly
 * (`src/wasm/steel_formats.wasm`) in a worker that holds each synced event's documents, so a
 * call sends only its arguments. `lib/formatsWasm.ts` is the other end; `docs/SYNC.md`.
 */
import wasmUrl from "@/wasm/steel_formats.wasm?url";

interface Exports {
  memory: WebAssembly.Memory;
  alloc(len: number): number;
  dealloc(ptr: number, len: number): void;
  compute_json(ptr: number, len: number): bigint;
  sources_hash(): bigint;
}

export type WorkerRequest =
  | { kind: "hash"; id: number }
  | { kind: "data"; event: string; collection: string; docs: unknown[] }
  | { kind: "drop"; event: string }
  | { kind: "call"; id: number; event: string; call: Record<string, unknown> };

export type WorkerAnswer = { id: number; ok?: unknown; error?: string; hash?: string | null };

/** The card reads, as the sync names them. */
const READOUTS = "@readouts";

interface Held {
  /** Collection → its documents as JSON, kept serialised: a call is assembled, not re-encoded. */
  json: Map<string, string>;
  /** Answers since the data last moved, by call. */
  answers: Map<string, string>;
}

const events = new Map<string, Held>();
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

function unpack(wasm: Exports, packed: bigint): string {
  const at = Number(packed >> 32n);
  const length = Number(packed & 0xffffffffn);
  // Through a fresh view: the call may have grown memory.
  const text = new TextDecoder().decode(new Uint8Array(wasm.memory.buffer, at, length));
  wasm.dealloc(at, length);
  return text;
}

function compute(wasm: Exports, text: string): string {
  const input = new TextEncoder().encode(text);
  const at = wasm.alloc(input.length);
  new Uint8Array(wasm.memory.buffer, at, input.length).set(input);
  const packed = wasm.compute_json(at, input.length);
  wasm.dealloc(at, input.length);
  return unpack(wasm, packed);
}

function held(event: string): Held {
  let h = events.get(event);
  if (!h) events.set(event, (h = { json: new Map(), answers: new Map() }));
  return h;
}

self.onmessage = async (message: MessageEvent<WorkerRequest>) => {
  const request = message.data;
  const reply = (answer: WorkerAnswer) => (self as unknown as Worker).postMessage(answer);
  if (request.kind === "data") {
    const h = held(request.event);
    h.json.set(request.collection, JSON.stringify(request.docs));
    h.answers.clear();
    return;
  }
  if (request.kind === "drop") {
    events.delete(request.event);
    return;
  }
  const wasm = await load();
  if (request.kind === "hash") {
    reply({ id: request.id, hash: wasm ? unpack(wasm, wasm.sources_hash()) : null });
    return;
  }
  if (!wasm) {
    reply({ id: request.id, error: "the formats did not load" });
    return;
  }
  const h = held(request.event);
  const key = JSON.stringify(request.call);
  let text = h.answers.get(key);
  if (text === undefined) {
    const data = [...h.json].filter(([name]) => name !== READOUTS).map(([name, docs]) => `${JSON.stringify(name)}:${docs}`);
    const body = key.slice(0, -1); // the call's own fields, without its closing brace
    const glue = body.length > 1 ? "," : "";
    try {
      text = compute(wasm, `${body}${glue}"data":{${data.join(",")}},"readouts":${h.json.get(READOUTS) ?? "[]"}}`);
    } catch (e) {
      // A trap (a panic, with `panic = abort`) leaves the instance unusable: load a new one.
      loading = null;
      reply({ id: request.id, error: String(e) });
      return;
    }
    h.answers.set(key, text);
  }
  const answer = JSON.parse(text) as { ok?: unknown; error?: string };
  reply({ id: request.id, ...answer });
};
