// Brings a race onto a tent and has the tent take it, as somebody at the finish does before
// the first start (`docs/BENCHMARK.md`):
//   node bench/tent.mjs <tent url> <plan.json>     — or `node bench/tent.mjs token`, an ID token
import { readFileSync } from "node:fs";

import { ask, signIn, sleep } from "./lib.mjs";

const token = await signIn();
if (process.argv[2] === "token") {
  console.log(token);
  process.exit(0);
}
const tent = process.argv[2];
const plan = JSON.parse(readFileSync(process.argv[3], "utf8"));
const base = `${tent}/api/events/${plan.event.id}`;
const post = async (path) => {
  const res = await fetch(`${base}${path}`, { method: "POST", headers: { authorization: `Bearer ${token}`, "content-type": "application/json" }, body: "{}" });
  return `${res.status}${res.ok ? "" : ` ${(await res.text()).slice(0, 160)}`}`;
};
const started = Date.now();
console.log(`join ${await post("/join")}`);
// Taking it is what brings it: the tent claims the race and reads everything the cloud holds
// of it — every runner, every card so far — before it is the one that writes.
console.log(`take ${await post("/take")}`);
const held = async (path, key) => {
  const answer = await ask(null, "", `${base}${path}`, { token });
  return key ? (answer?.[key] ?? 0) : Array.isArray(answer) ? answer.length : 0;
};
const cards = plan.people.filter((p) => p.read).length;
for (;;) {
  const [runners, reads] = [await held("/plugins/multiday/data/competitors"), await held("/readouts/count", "total")];
  const master = await ask(null, "", `${base}/master`, { token });
  if (runners >= plan.runners && reads >= cards && master?.is_master) break;
  if (Date.now() - started > 300_000) throw new Error(`after five minutes the tent holds ${runners} runners and ${reads} cards: ${JSON.stringify(master).slice(0, 300)}`);
  await sleep(1000);
}
console.log(`the tent holds the race, ${plan.runners} runners and ${cards} cards, ${((Date.now() - started) / 1000).toFixed(1)} s after it was asked to`);
