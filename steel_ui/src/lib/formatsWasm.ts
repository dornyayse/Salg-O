/**
 * The page's end of the formats worker (`lib/formatsWorker.ts`): feeds it a synced event's
 * documents and asks it the calls a screen would otherwise post to `…/call/{function}`.
 * `undefined` from {@link computeHere} means "ask the server" — no worker, no WebAssembly, or an
 * error — so the caller never has to know which answered. `docs/SYNC.md`.
 */
import type { WorkerAnswer, WorkerRequest } from "./formatsWorker";

let worker: Worker | null | undefined;
let nextId = 1;
const waiting = new Map<number, (answer: WorkerAnswer) => void>();
let hash: Promise<string | null> | undefined;

function theWorker(): Worker | null {
  if (worker !== undefined) return worker;
  if (typeof Worker === "undefined" || typeof WebAssembly === "undefined") return (worker = null);
  try {
    worker = new Worker(new URL("./formatsWorker.ts", import.meta.url), { type: "module" });
    worker.onmessage = (message: MessageEvent<WorkerAnswer>) => {
      waiting.get(message.data.id)?.(message.data);
      waiting.delete(message.data.id);
    };
    worker.onerror = () => {
      for (const resolve of waiting.values()) resolve({ id: 0, error: "the formats worker failed" });
      waiting.clear();
    };
  } catch {
    worker = null;
  }
  return worker;
}

type Asked = { kind: "hash" } | { kind: "call"; event: string; call: Record<string, unknown> };

function ask(request: Asked): Promise<WorkerAnswer> {
  const w = theWorker();
  if (!w) return Promise.resolve({ id: 0, error: "no worker" });
  const id = nextId++;
  return new Promise((resolve) => {
    waiting.set(id, resolve);
    w.postMessage({ ...request, id } as WorkerRequest);
  });
}

/** The fingerprint of the formats this page carries, or `null` when they cannot run here. */
export function formatsHere(): Promise<string | null> {
  hash ??= ask({ kind: "hash" }).then((a) => a.hash ?? null);
  return hash;
}

/** Hands the worker one collection of an event, replacing what it held. */
export function feedFormats(event: string, collection: string, docs: unknown[]) {
  theWorker()?.postMessage({ kind: "data", event, collection, docs } satisfies WorkerRequest);
}

/** Forgets an event. */
export function dropFormats(event: string) {
  worker?.postMessage({ kind: "drop", event } satisfies WorkerRequest);
}

/** One call, worked out here; `undefined` when it could not be. */
export async function computeHere(event: string, call: Record<string, unknown>): Promise<unknown> {
  const answer = await ask({ kind: "call", event, call });
  return answer.error !== undefined || !("ok" in answer) ? undefined : answer.ok;
}
