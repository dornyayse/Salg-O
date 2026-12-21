// The benchmark's results as tables: `node bench/report.mjs [results dir]` (`docs/BENCHMARK.md`).
import { readdirSync, readFileSync } from "node:fs";

const dir = process.argv[2] ?? "/fast/bench/results";
const runs = readdirSync(dir).filter((f) => f.endsWith(".json")).map((f) => JSON.parse(readFileSync(`${dir}/${f}`, "utf8")));
runs.sort((a, b) => a.runners - b.runners || a.label.localeCompare(b.label));
const p95 = (run, kind) => Object.entries(run.requests).find(([k]) => k.startsWith(kind))?.[1]?.p95 ?? "–";
const server = (run) => {
  const all = Object.entries(run.containers).filter(([name]) => name.includes("server"));
  return { cpu: Math.max(...all.map(([, c]) => c.cpu_max)), mb: Math.max(...all.map(([, c]) => c.mb_max)) };
};

console.log("| Runners | Organisers | Spectators | Reads/min | Server | Holds | Card read p95 | Sync p95 | Spectator p95 | Hall screen p95 | Opening a page | Server CPU max | Server memory max | Failed |");
console.log("|---|---|---|---|---|---|---|---|---|---|---|---|---|---|");
for (const run of runs) {
  const s = server(run);
  const opening = Object.values(run.opening)[0];
  console.log(
    `| ${run.runners} | ${run.organisers} | ${run.spectators} | ${run.reads_per_minute} | ${run.label} | ${run.verdict.holds ? "yes" : "**no**"} | ${p95(run, "finish")} ms | ${p95(run, "organiser: sync")} ms | ${p95(run, "spectator")} ms | ${p95(run, "hall screen")} ms | ${opening ? `${opening.p50} ms, ${opening.kb_each} kB` : "–"} | ${s.cpu}% | ${s.mb} MB | ${run.verdict.failed_requests}${run.verdict.servers_survived ? "" : " (server killed)"} |`,
  );
}

// What the store holds, a runner: entered and drawn, a card read, a start tick with it.
console.log("\n| Runners | Store, entered | per runner | per card read | per read and tick under load | A whole day, projected |");
console.log("|---|---|---|---|---|---|");
const seen = new Set();
for (const run of runs) {
  if (seen.has(run.runners)) continue;
  seen.add(run.runners);
  const m = run.store_mb;
  const entry = (m.entered - m.empty) / run.runners;
  const card = (m.read - m.entered) / Math.max(1, m.cards_read);
  const reads = Object.entries(run.requests).find(([k]) => k.startsWith("finish"))?.[1]?.count ?? 0;
  const live = reads ? (m.after - m.before) / reads : 0;
  const day = m.empty + run.runners * (entry + Math.max(card, live));
  console.log(`| ${run.runners} | ${m.entered} MB | ${(entry * 1024).toFixed(1)} kB | ${(card * 1024).toFixed(1)} kB | ${(live * 1024).toFixed(1)} kB | ${Math.round(day)} MB |`);
}
