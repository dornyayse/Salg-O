// Shared by the benchmark's scripts (`docs/BENCHMARK.md`): signing in, asking, measuring.
import { homedir } from "node:os";
import { join } from "node:path";
import { execFile } from "node:child_process";
import { readFileSync } from "node:fs";
import { promisify } from "node:util";

const run = promisify(execFile);
export const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/** The servers under test, asked in turn as a load balancer would. */
export function servers(replicas) {
  // `BENCH_CLOUD` is a cloud somewhere else — a deployment behind its proxy — in place of the
  // servers `stack.sh` starts here.
  const bases = process.env.BENCH_CLOUD ? [process.env.BENCH_CLOUD.replace(/\/+$/, "")] : Array.from({ length: replicas }, (_, n) => `http://127.0.0.1:${18090 + n}`);
  let next = 0;
  return { bases, pick: () => bases[next++ % bases.length] };
}

/**
 * An ID token for the account the race is built and run as: `BENCH_USER` is a file whose second
 * line is the password of `BENCH_EMAIL`. Asked of Firebase as a browser would, with the web
 * config the page itself carries.
 */
export async function signIn() {
  const lines = readFileSync(process.env.BENCH_USER ?? join(homedir(), "work/test_user"), "utf8").split("\n").map((s) => s.trim());
  const email = process.env.BENCH_EMAIL ?? "test1@dornyayse.hu";
  const password = lines[1];
  const config = readFileSync(new URL("../steel_ui/src/firebase.ts", import.meta.url), "utf8");
  const key = /apiKey:\s*"([^"]+)"/.exec(config)?.[1];
  if (!key) throw new Error("no web key in steel_ui/src/firebase.ts");
  const res = await fetch(`https://identitytoolkit.googleapis.com/v1/accounts:signInWithPassword?key=${key}`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ email, password, returnSecureToken: true }),
  });
  if (!res.ok) throw new Error(`sign-in answered ${res.status}: ${(await res.json().catch(() => ({})))?.error?.message ?? ""}`);
  return (await res.json()).idToken;
}

/** Latencies and failures by kind of request. */
export class Timings {
  kinds = new Map();
  add(kind, ms, ok, bytes = 0) {
    let k = this.kinds.get(kind);
    if (!k) this.kinds.set(kind, (k = { ms: [], failed: 0, bytes: 0, errors: new Map() }));
    k.ms.push(ms);
    k.bytes += bytes;
    if (ok !== true) {
      k.failed += 1;
      k.errors.set(String(ok), (k.errors.get(String(ok)) ?? 0) + 1);
    }
  }
  summary(seconds) {
    const out = {};
    for (const [kind, k] of this.kinds) {
      const sorted = [...k.ms].sort((a, b) => a - b);
      const at = (p) => Math.round(sorted[Math.min(sorted.length - 1, Math.floor(sorted.length * p))] ?? 0);
      out[kind] = {
        count: sorted.length,
        per_second: +(sorted.length / seconds).toFixed(2),
        p50: at(0.5),
        p95: at(0.95),
        max: at(1),
        failed: k.failed,
        kb_each: +(k.bytes / 1024 / Math.max(1, sorted.length)).toFixed(1),
        ...(k.errors.size ? { errors: Object.fromEntries(k.errors) } : {}),
      };
    }
    return out;
  }
}

/** One request, timed into `timings` under `kind`; the parsed answer, or null. */
export async function ask(timings, kind, url, { method = "GET", token, body, timeout = 30_000 } = {}) {
  const started = performance.now();
  try {
    const res = await fetch(url, {
      method,
      headers: { ...(token ? { authorization: `Bearer ${token}` } : {}), ...(body !== undefined ? { "content-type": "application/json" } : {}) },
      body: body === undefined ? undefined : JSON.stringify(body),
      signal: AbortSignal.timeout(timeout),
    });
    const text = await res.text();
    timings?.add(kind, performance.now() - started, res.ok ? true : res.status, text.length);
    if (!res.ok) return null;
    return text ? JSON.parse(text) : null;
  } catch (error) {
    timings?.add(kind, performance.now() - started, error.name === "TimeoutError" ? "timeout" : (error.cause?.code ?? error.name));
    return null;
  }
}

/** The same, failing loudly: for building a race, where a lost write is a wrong race. */
export async function must(url, options) {
  for (let attempt = 0; ; attempt++) {
    const timings = new Timings();
    const answer = await ask(timings, "x", url, options);
    const s = timings.summary(1).x;
    if (s.failed === 0) return answer;
    if (attempt >= 4) throw new Error(`${options?.method ?? "GET"} ${url}: ${JSON.stringify(s.errors)}`);
    await sleep(500 * (attempt + 1));
  }
}

const number = (text) => {
  const m = /([\d.]+)\s*([KMG]i?B|B)/i.exec(text);
  if (!m) return 0;
  const unit = m[2].toUpperCase();
  return +m[1] * (unit.startsWith("G") ? 1024 : unit.startsWith("M") ? 1 : unit.startsWith("K") ? 1 / 1024 : 1 / 1048576);
};

/** Samples the containers' CPU and memory until stopped; `cpu` is of one core, in percent. */
export function watchContainers(everyMs = 2000) {
  const samples = new Map();
  let going = true;
  const loop = (async () => {
    while (going) {
      try {
        const { stdout } = await run("docker", ["stats", "--no-stream", "--format", "{{.Name}}|{{.CPUPerc}}|{{.MemUsage}}"]);
        for (const line of stdout.split("\n")) {
          const [name, cpu, memory] = line.split("|");
          if (!name?.startsWith("steel-bench-")) continue;
          let s = samples.get(name);
          if (!s) samples.set(name, (s = { cpu: [], mb: [] }));
          s.cpu.push(parseFloat(cpu));
          s.mb.push(number(memory.split("/")[0]));
        }
      } catch {
        // A sample lost is a sample lost.
      }
      await sleep(everyMs);
    }
  })();
  return async () => {
    going = false;
    await loop;
    const out = {};
    for (const [name, s] of samples) {
      const mean = (a) => a.reduce((x, y) => x + y, 0) / Math.max(1, a.length);
      out[name] = { cpu_mean: +mean(s.cpu).toFixed(1), cpu_max: +Math.max(0, ...s.cpu).toFixed(1), mb_max: Math.round(Math.max(0, ...s.mb)), mb_end: Math.round(s.mb.at(-1) ?? 0) };
    }
    return out;
  };
}

/** Whether each server and tent is still the process that was started: not killed for memory, not restarted. */
export async function serversAlive() {
  const { stdout } = await run("docker", ["ps", "-a", "--filter", "name=steel-bench-", "--format", "{{.Names}}"]);
  const out = {};
  for (const name of stdout.split("\n").filter((n) => n && !n.includes("redis"))) {
    const { stdout: state } = await run("docker", ["inspect", "-f", "{{.State.Running}} {{.State.OOMKilled}} {{.State.ExitCode}}", name]);
    const [running, oom, code] = state.trim().split(" ");
    out[name] = { running: running === "true", killed_for_memory: oom === "true" };
    // One that stopped says why, in its own last words.
    if (running !== "true") {
      const said = await run("docker", ["logs", "--tail", "25", name]).then((r) => `${r.stdout}${r.stderr}`, () => "");
      out[name].exit_code = Number(code);
      out[name].last_words = said.replace(/\u001b\[[0-9;]*m/g, "").split("\n").filter(Boolean).slice(-25);
    }
  }
  return out;
}

/**
 * How often each container was held back by its CPU limit, as the kernel counts it: of the
 * hundred-millisecond periods it ran in, how many it used its allowance up in, and for how
 * long it then stood still. A server that averages a third of its CPU and is still slow is
 * one that spends its allowance in bursts.
 */
export async function throttling() {
  const { stdout } = await run("docker", ["ps", "--filter", "name=steel-bench-", "--format", "{{.Names}} {{.ID}}"]);
  const out = {};
  for (const line of stdout.split("\n").filter(Boolean)) {
    const [name, id] = line.split(" ");
    try {
      const { stdout: found } = await run("sh", ["-c", `find /sys/fs/cgroup -path "*${id}*" -name cpu.stat | head -1`]);
      const stat = Object.fromEntries(readFileSync(found.trim(), "utf8").trim().split("\n").map((l) => l.split(" ")));
      out[name] = { periods: +stat.nr_periods, throttled: +stat.nr_throttled, held_back_seconds: +(+stat.throttled_usec / 1e6).toFixed(1), cpu_seconds: +(+stat.usage_usec / 1e6).toFixed(1) };
    } catch {
      // Not a limit this machine lets us read.
    }
  }
  return out;
}

/** What the store holds, in megabytes. */
export async function redisMemory() {
  // Nothing to ask where the cloud is somewhere else (`BENCH_CLOUD`).
  const { stdout } = await run("docker", ["exec", "steel-bench-redis", "redis-cli", "info", "memory"]).catch(() => ({ stdout: "" }));
  return +(+(/used_memory:(\d+)/.exec(stdout)?.[1] ?? 0) / 1048576).toFixed(1);
}
