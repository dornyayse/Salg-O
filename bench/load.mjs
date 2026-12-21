// A race's busiest stretch, played against the benchmark's server (`docs/BENCHMARK.md`):
//   node bench/load.mjs <plan.json> <result.json> [--seconds 180] [--organisers 10] [--spectators 200]
//                       [--reads-per-minute N] [--replicas 1] [--label text]
//                       [--phones 3] [--tent http://127.0.0.1:18201 --tent-organisers 10]
//
// With `--tent` the race is run from a tent that holds it: the finish's cards and the tent's
// own organisers go to the tent, which relays to the cloud; the phones at the start are out
// on the mobile network, so their ticks go into the cloud's queue for the tent to collect;
// everybody else is on the cloud as before. Without it, everything goes to the cloud.
//
// Who is simulated, each as the page it stands for behaves:
//   - the finish: cards read at a steady rate, one request a card;
//   - the start: a runner ticked off for every card read, from `--phones` phones in turn;
//   - organisers: a page each, connected to the race's stream, which on a change (once a second
//     at most) syncs its copy and asks for the newest rows of the read log, as the finish screen does;
//   - spectators: nobody signed in, their own class of the results every thirty seconds — of
//     the day being run, or (on a race of several days, three in ten of them) of the standings;
//   - a hall's screen: the whole results on every change, once a second at most.
import { randomUUID } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";

import { Timings, ask, redisMemory, servers, serversAlive, signIn, sleep, throttling, watchContainers } from "./lib.mjs";

const args = process.argv.slice(2);
const flag = (name, fallback) => {
  const at = args.indexOf(`--${name}`);
  return at >= 0 ? args[at + 1] : fallback;
};
const plan = JSON.parse(readFileSync(args[0], "utf8"));
const resultFile = args[1];
const seconds = Number(flag("seconds", 180));
const organisers = Number(flag("organisers", 10));
const spectators = Number(flag("spectators", 200));
// A whole field through the finish in an hour: about twice a real morning's busiest stretch.
const readsPerMinute = Number(flag("reads-per-minute", Math.max(6, Math.round(plan.runners / 60))));
const replicas = Number(flag("replicas", 1));
const tent = flag("tent", "");
const tentOrganisers = tent ? Number(flag("tent-organisers", 0)) : 0;
const phones = Math.max(1, Number(flag("phones", 1)));
const { pick } = servers(replicas);
const token = await signIn();
const eid = plan.event.id;
const base = `/api/events/${eid}`;
const timings = new Timings();
let running = true;
const jobs = [];

const cardOf = (p) => {
  const controls = plan.courses[p.classId];
  const start = plan.zero + p.minute * 60;
  const length = 2400 + Math.floor(Math.random() * 3000);
  const punches = [{ control: "START", timestamp: start }];
  controls.forEach((code, k) => punches.push({ control: code, timestamp: Math.round(start + ((k + 1) / (controls.length + 1)) * length) }));
  punches.push({ control: "FINISH", timestamp: start + length });
  return { id: randomUUID().replaceAll("-", ""), card_number: p.card, punches, ...((plan.days ?? 1) > 1 ? { stage_id: plan.stage } : {}) };
};

/** The race's change stream; `onChange` at most once a second, as a page takes it. */
function listen(kind, auth, onChange, origin = pick) {
  let due = false;
  let last = 0;
  const told = () => {
    if (due) return;
    due = true;
    setTimeout(() => {
      due = false;
      last = Date.now();
      if (running) void onChange();
    }, Math.max(0, last + 1000 - Date.now()));
  };
  return (async () => {
    while (running) {
      try {
        const res = await fetch(`${origin()}${base}/live`, { headers: { accept: "text/event-stream", ...(auth ? { authorization: `Bearer ${token}` } : {}) } });
        if (!res.ok || !res.body) throw new Error(String(res.status));
        const decoder = new TextDecoder();
        for await (const chunk of res.body) {
          if (!running) return;
          if (decoder.decode(chunk, { stream: true }).includes("event: changed")) told();
        }
      } catch {
        timings.add(`${kind}: stream lost`, 0, "lost");
      }
      if (running) await sleep(1000);
    }
  })();
}

// ---- organisers ------------------------------------------------------------------------
const opened = new Timings();
const desks = [
  ...Array.from({ length: organisers }, () => ({ who: "organiser", origin: pick })),
  ...Array.from({ length: tentOrganisers }, () => ({ who: "tent organiser", origin: () => tent })),
];
for (const { who, origin } of desks) {
  const page = { cursors: {}, event_tag: undefined, busy: false };
  const sync = async (into, kind) => {
    const answer = await ask(into, kind, `${origin()}${base}/sync`, { method: "POST", token, body: { cursors: page.cursors, event_tag: page.event_tag } });
    if (!answer) return;
    page.event_tag = answer.event_tag;
    for (const [name, change] of Object.entries(answer.collections ?? {})) page.cursors[name] = change.cursor;
  };
  // Opening the page: the whole race, once.
  await sync(opened, `${who}: opening the race (whole copy)`);
  jobs.push(listen(who, true, async () => {
    if (page.busy) return;
    page.busy = true;
    await sync(timings, `${who}: sync after a change`);
    await ask(timings, `${who}: newest card reads`, `${origin()}${base}/readouts/recent`, { method: "POST", token, body: { page: 0, size: 50, filters: [] } });
    page.busy = false;
  }, origin));
}

// ---- a hall's screen -------------------------------------------------------------------
// On a race of several days the round is said, as the board says it: the one being run.
const round = (plan.days ?? 1) > 1 ? { stage_id: plan.stage } : {};
jobs.push(listen("hall screen", false, () => ask(timings, "hall screen: whole results", `${pick()}${base}/plugins/multiday/call/public_view`, { method: "POST", body: { stage: "stage_results", ...round } })));

// ---- spectators ------------------------------------------------------------------------
for (let n = 0; n < spectators; n++) {
  const cls = plan.classes[Math.floor(Math.random() * plan.classes.length)].id;
  const standings = (plan.days ?? 1) > 1 && Math.random() < 0.3;
  const board = standings ? { stage: "overall" } : { stage: "stage_results", ...round };
  const kind = standings ? "spectator: own class of the standings" : "spectator: own class";
  let known;
  jobs.push((async () => {
    await sleep(Math.random() * 30_000);
    while (running) {
      const answer = await ask(timings, kind, `${pick()}${base}/plugins/multiday/call/public_view`, { method: "POST", body: { ...board, class: cls, ...(known ? { known } : {}) } });
      if (answer?.tag) known = answer.tag;
      await sleep(30_000);
    }
  })());
}

// ---- the finish and the start ----------------------------------------------------------
const waiting = plan.people.filter((p) => !p.read);
const every = 60_000 / readsPerMinute;
jobs.push((async () => {
  let n = 0;
  const from = Date.now();
  while (running && n < waiting.length) {
    const p = waiting[n++];
    void ask(timings, "finish: a card read", `${tent || pick()}${base}/readouts`, { method: "POST", token, body: { readouts: [cardOf(p)] } });
    // The start's phones take the runners in turn. A race held by a tent is written through
    // the cloud's queue, which the tent collects; one the cloud holds is written straight.
    const tick = { id: `${plan.stage}-${p.id}`, stage_id: plan.stage, competitor_id: p.id, status: "started", at: new Date().toISOString(), by_card: p.card };
    const phone = `start phone ${(n % phones) + 1}`;
    if (tent) {
      void ask(timings, `${phone}: a tick into the cloud's queue`, `${pick()}${base}/queue`, {
        method: "POST", token, body: { id: randomUUID(), kind: "plugin_update", plugin_id: "multiday", collection: "start_checks", doc_id: tick.id, doc: tick },
      });
    } else {
      void ask(timings, `${phone}: a runner ticked`, `${pick()}${base}/plugins/multiday/data/start_checks/${tick.id}`, { method: "PUT", token, body: tick });
    }
    await sleep(Math.max(0, from + n * every - Date.now()));
  }
})());

// ---- how far the cloud is behind the tent ----------------------------------------------
const count = async (origin, path, key) => {
  const answer = await ask(null, "", `${origin}${base}${path}`, { token });
  return key ? (answer?.[key] ?? null) : Array.isArray(answer) ? answer.length : null;
};
const behind = [];
if (tent) {
  jobs.push((async () => {
    while (running) {
      const [here, there] = await Promise.all([count(tent, "/readouts/count", "total"), count(pick(), "/readouts/count", "total")]);
      if (here !== null && there !== null) behind.push(here - there);
      await sleep(2000);
    }
  })());
}

// ---- measure ---------------------------------------------------------------------------
const stop = watchContainers();
const heldBefore = await throttling();
const storeBefore = await redisMemory();
await sleep(seconds * 1000);
running = false;
const containers = await stop();
// How much of the run each container stood still at its CPU limit.
const heldAfter = await throttling();
const held = Object.fromEntries(Object.entries(heldAfter).filter(([name]) => heldBefore[name]).map(([name, now]) => {
  const was = heldBefore[name];
  return [name, { periods: now.periods - was.periods, throttled: now.throttled - was.throttled, held_back_seconds: +(now.held_back_seconds - was.held_back_seconds).toFixed(1), cpu_seconds: +(now.cpu_seconds - was.cpu_seconds).toFixed(1) }];
}));
// With a tent: how long until the cloud holds everything the tent does — the cards, and the
// ticks that went the other way through the queue.
let settled = null;
if (tent) {
  const from = Date.now();
  for (;;) {
    const [cards, ticks] = await Promise.all([
      Promise.all([count(tent, "/readouts/count", "total"), count(pick(), "/readouts/count", "total")]),
      Promise.all([count(tent, "/plugins/multiday/data/start_checks"), count(pick(), "/plugins/multiday/data/start_checks")]),
    ]);
    settled = { seconds: +((Date.now() - from) / 1000).toFixed(1), cards_tent: cards[0], cards_cloud: cards[1], ticks_tent: ticks[0], ticks_cloud: ticks[1] };
    settled.same = cards[0] === cards[1] && ticks[0] === ticks[1];
    if (settled.same || Date.now() - from > 90_000) break;
    await sleep(1000);
  }
}
// What the servers themselves counted (`docs/STATISTICS.md`): per route, the time, the storage
// calls and the bytes — each replica's own, since each counts what it served — and what the
// formats' functions took (`/metrics`).
const { bases } = servers(replicas);
const counted = [];
for (const origin of [...bases, ...(tent ? [tent] : [])]) {
  const stats = await ask(null, "", `${origin}${base}/stats?days=1`, { token });
  const metrics = await fetch(`${origin}/metrics`).then((r) => r.text()).catch(() => "");
  counted.push({ origin, report: stats?.report ?? null, metrics });
}
const alive = await serversAlive();
const storeAfter = await redisMemory();
const requests = timings.summary(seconds);
const worst = (kinds) => Math.max(0, ...Object.entries(requests).filter(([k]) => kinds.some((x) => k.startsWith(x)) && !k.includes("stream lost")).map(([, v]) => v.p95));
const failed = Object.values(requests).reduce((sum, r) => sum + r.failed, 0);
const result = {
  label: flag("label", ""),
  at: new Date().toISOString(),
  runners: plan.runners,
  days: plan.days ?? 1,
  classes: plan.classes.length,
  organisers,
  tent: tent || null,
  tent_organisers: tentOrganisers,
  phones,
  spectators,
  reads_per_minute: readsPerMinute,
  seconds,
  replicas,
  opening: opened.summary(1),
  requests,
  containers,
  held_at_cpu_limit: held,
  alive,
  store_mb: { ...plan.store_mb, before: storeBefore, after: storeAfter },
  // With a tent: how many cards the cloud was behind it by, sampled, and how it ended.
  behind: tent ? { samples: behind.length, mean: +(behind.reduce((a, b) => a + b, 0) / Math.max(1, behind.length)).toFixed(1), max: Math.max(0, ...behind) } : null,
  settled,
  counted,
  verdict: {
    failed_requests: failed,
    // What somebody at a desk waits for, and what a spectator does.
    p95_desk_ms: worst(["organiser", "tent organiser", "finish", "start"]),
    p95_spectator_ms: worst(["spectator"]),
    servers_survived: Object.values(alive).every((s) => s.running && !s.killed_for_memory),
  },
};
if (tent) result.verdict.cloud_caught_up = Boolean(settled?.same);
result.verdict.holds = (!tent || result.verdict.cloud_caught_up) && result.verdict.servers_survived && failed === 0 && result.verdict.p95_desk_ms <= 1000 && result.verdict.p95_spectator_ms <= 1000;
if (resultFile) writeFileSync(resultFile, JSON.stringify(result, null, 2));
const row = (name, r) => `  ${name.padEnd(40)} ${String(r.count).padStart(6)}  p50 ${String(r.p50).padStart(5)} ms  p95 ${String(r.p95).padStart(5)} ms  max ${String(r.max).padStart(6)} ms  ${String(r.kb_each).padStart(7)} kB${r.failed ? `  FAILED ${r.failed} ${JSON.stringify(r.errors)}` : ""}`;
console.log(`${plan.runners} runners, ${organisers} organisers, ${spectators} spectators, ${readsPerMinute} reads/min, ${seconds} s${result.label ? ` — ${result.label}` : ""}`);
for (const [name, r] of Object.entries(result.opening)) console.log(row(name, r));
for (const [name, r] of Object.entries(requests)) console.log(row(name, r));
for (const [name, c] of Object.entries(containers)) {
  const h = held[name];
  console.log(`  ${name.padEnd(40)} cpu ${c.cpu_mean}% mean, ${c.cpu_max}% max; memory ${c.mb_max} MB max${h ? `; at its CPU limit in ${h.throttled} of ${h.periods} periods, held back ${h.held_back_seconds} s` : ""}`);
}
if (tent) console.log(`  cloud behind the tent by ${result.behind.mean} cards on average, ${result.behind.max} at most; ${JSON.stringify(settled)}`);
console.log(`  store ${storeBefore} → ${storeAfter} MB;  ${result.verdict.holds ? "HOLDS" : "DOES NOT HOLD"} ${JSON.stringify(result.verdict)}`);
process.exit(0);
