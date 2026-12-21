// Builds a race of a given size on the benchmark's server, for the load to be run against:
//   node bench/race.mjs <runners> <plan.json> [share already read, 0.4]
// With STAGES=3 it is the last day of a three-day race: the days before are run and read in
// full — every runner's card, so two days of results stand behind the one being run — and
// the last has the share given.
// `docs/BENCHMARK.md`. The race is public, has one round, and looks like a large one does:
// classes of uneven size, courses shared between them, twelve to twenty-five controls a course.
import { randomUUID } from "node:crypto";
import { writeFileSync } from "node:fs";

import { must, redisMemory, servers, signIn } from "./lib.mjs";

const runners = Number(process.argv[2] ?? 1000);
const planFile = process.argv[3] ?? `plan-${runners}.json`;
const shareRead = Number(process.argv[4] ?? 0.4);
const days = Math.max(1, Number(process.env.STAGES ?? 1));
const { pick } = servers(Number(process.env.BENCH_REPLICAS ?? 1));
const token = await signIn();
const api = (method, path, body) => must(`${pick()}/api${path}`, { method, token, body, timeout: 120_000 });

/** `work` over `items`, `width` at a time. */
// `BENCH_POOL` and `BENCH_PAUSE_MS` slow the building down, for a cloud behind a proxy that
// counts requests: one at a time with a pause between is under any limit worth having.
const WIDEST = Number(process.env.BENCH_POOL ?? 0);
const PAUSE = Number(process.env.BENCH_PAUSE_MS ?? 0);
async function pool(items, width, work) {
  let next = 0;
  await Promise.all(Array.from({ length: WIDEST ? Math.min(width, WIDEST) : width }, async () => {
    while (next < items.length) {
      await work(items[next++]);
      if (PAUSE) await new Promise((done) => setTimeout(done, PAUSE));
    }
  }));
}
// A fixed generator, so two builds of one size are the same race.
let seed = 20260815;
const random = () => ((seed = (seed * 1664525 + 1013904223) >>> 0) / 2 ** 32);

const started = Date.now();
const today = new Date().toISOString().slice(0, 10);
const made = await api("POST", "/events", {
  name: `Mérés ${runners} (törölhető)`,
  preset_id: "individual_one_round",
  schema: { plugin_id: "multiday", schema_id: "individual", config: { start_date: today } },
});
const event = made.event ?? made;
const base = `/events/${event.id}/plugins/multiday`;
const put = (collection, id, doc) => api("PUT", `${base}/data/${collection}/${id}`, { id, ...doc });
const first = (await api("GET", `${base}/data/stages`))[0];
const ZERO = 8 * 3600;
// The rounds, the last of them today and the one being run.
const dayOf = (n) => new Date(Date.now() - (days - 1 - n) * 86_400_000).toISOString().slice(0, 10);
const stages = [];
for (let n = 0; n < days; n++) {
  const doc = { ...first, id: n === 0 ? first.id : `day${n + 1}`, name: days > 1 ? `${n + 1}. nap` : first.name, day: n + 1, date: dayOf(n), zero_time: "08:00", distance: "long" };
  await put("stages", doc.id, doc);
  stages.push(doc);
}
const stage = stages.at(-1);
if (days > 1) await api("PUT", `/events/${event.id}/readouts_into`, { active_stage: stage.id, accepting_readouts: true });

// Classes: both sexes of each age, then lettered men's and women's elite fields as it grows.
const ages = ["10", "12", "14", "16", "18", "20", "21A", "21B", "21Br", "35", "40", "45", "50", "55", "60", "65", "70", "75", "80"];
const wanted = Math.max(8, Math.min(120, Math.round(runners / 75)));
const names = [];
for (const age of ages) for (const sex of ["F", "N"]) names.push(`${sex}${age}`);
for (let n = 1; names.length < wanted; n++) for (const sex of ["F", "N"]) names.push(`${sex}21-${n}`);
const classes = names.slice(0, wanted).map((name, n) => ({ id: `c${String(n).padStart(3, "0")}`, name, weight: 0.3 + random() * 1.7 }));
await pool(classes, 8, (c) => put("categories", c.id, { name: c.name }));

// Courses: two classes to a course, as small fields are put together.
const courses = [];
for (let n = 0; n < classes.length; n += 2) {
  const controls = Array.from({ length: 12 + Math.floor(random() * 14) }, () => String(31 + Math.floor(random() * 170)));
  courses.push({ id: `k${String(n / 2).padStart(3, "0")}`, number: n / 2 + 1, classes: classes.slice(n, n + 2).map((c) => c.id), controls });
}
for (const [n, day] of stages.entries()) {
  await pool(courses, 8, (k) => put("courses", `${k.id}d${n + 1}`, { stage_id: day.id, number: k.number, name: String(k.number), category_ids: k.classes, controls: [...k.controls, "100"] }));
}
const controlsOf = new Map(courses.flatMap((k) => k.classes.map((c) => [c, [...k.controls, "100"]])));

// Runners, dealt to the classes by weight, each drawn a start two minutes after the last of theirs.
const total = classes.reduce((sum, c) => sum + c.weight, 0);
const clubs = Array.from({ length: 80 }, (_, n) => `Minta Tájfutó Egyesület ${n + 1}`);
const people = [];
const nextStart = new Map();
for (let n = 0; n < runners; n++) {
  let at = random() * total;
  const cls = classes.find((c) => (at -= c.weight) <= 0) ?? classes[0];
  const minute = nextStart.get(cls.id) ?? 0;
  nextStart.set(cls.id, minute + 2);
  people.push({ id: `r${String(n).padStart(6, "0")}`, card: String(7_000_000 + n), classId: cls.id, minute, club: clubs[Math.floor(random() * clubs.length)], n });
}
const memoryEmpty = await redisMemory();
await pool(people, 32, async (p) => {
  await put("competitors", p.id, { name: `Minta Futó ${p.n + 1}`, last_name: "Minta", first_name: `Futó ${p.n + 1}`, club: p.club, category_id: p.classId, si_card: p.card, birth_year: 1950 + (p.n % 60) });
  for (const day of stages) {
    await put("start_list", `${day.id}-${p.id}`, { stage_id: day.id, category_id: p.classId, competitor_id: p.id, start_minute: p.minute, method: "drawn" });
  }
});
await api("PUT", `/events/${event.id}/visibility`, { visibility: "public" });
const memoryEntered = await redisMemory();
console.log(`${runners} runners in ${classes.length} classes on ${courses.length} courses, entered and drawn in ${Math.round((Date.now() - started) / 1000)} s`);

/** One runner's card as a station reads it: a clean run, forty to ninety minutes long. */
function cardOf(p, day = stage) {
  const controls = controlsOf.get(p.classId);
  const start = ZERO + p.minute * 60;
  const length = 2400 + Math.floor(random() * 3000);
  const punches = [{ control: "START", timestamp: start }];
  controls.forEach((code, k) => punches.push({ control: code, timestamp: Math.round(start + ((k + 1) / (controls.length + 1)) * length) }));
  punches.push({ control: "FINISH", timestamp: start + length });
  return { id: randomUUID().replaceAll("-", ""), card_number: p.card, punches, ...(days > 1 ? { stage_id: day.id, read_at: `${day.date}T12:00:00Z` } : {}) };
}

// The days before, run and read: everybody's card, and everybody ticked off at the start.
const readStarted = Date.now();
for (const day of stages.slice(0, -1)) {
  await pool(people, 16, async (p) => {
    await api("POST", `/events/${event.id}/readouts`, { readouts: [cardOf(p, day)] });
    await put("start_checks", `${day.id}-${p.id}`, { stage_id: day.id, competitor_id: p.id, status: "started", at: `${day.date}T08:00:00Z` });
  });
}
const memoryBefore = await redisMemory();
// The share of the field already in: results tables are full ones, and the store holds a morning.
const already = people.filter(() => random() < shareRead);
await pool(already, 16, async (p) => {
  await api("POST", `/events/${event.id}/readouts`, { readouts: [cardOf(p)] });
  p.read = true;
});
const memoryRead = await redisMemory();
if (days > 1) console.log(`${days - 1} days before, ${(days - 1) * runners} cards: the store at ${memoryBefore} MB`);
console.log(`${already.length} cards read in ${Math.round((Date.now() - readStarted) / 1000)} s`);

writeFileSync(planFile, JSON.stringify({
  runners,
  days,
  event: { id: event.id, slug: event.slug },
  stage: stage.id,
  zero: ZERO,
  classes: classes.map(({ id, name }) => ({ id, name })),
  courses: Object.fromEntries(controlsOf),
  people: people.map(({ id, card, classId, minute, read }) => ({ id, card, classId, minute, read: Boolean(read) })),
  store_mb: { empty: memoryEmpty, entered: memoryEntered, days_before: memoryBefore, read: memoryRead, cards_read: already.length },
}));
console.log(`store: ${memoryEmpty} MB empty, ${memoryEntered} MB entered, ${memoryRead} MB with ${already.length} cards — ${planFile}`);
