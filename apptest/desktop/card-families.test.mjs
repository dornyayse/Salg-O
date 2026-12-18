// Every SI card family a station reads, through the whole readout on the Linux window: the demo
// station invents the card as that family (its settings' card type), the page reads it from that
// family's own memory layout as a station's bytes would be read, the desk says whose run it was,
// and the stored read must carry what was meant. On a race shaped like a Mátrix one: three
// classes on their own courses, free start, cards not tied to entries. docs/TESTING_THE_APP.md.
import { after, before, test, afterEach } from "node:test";
import assert from "node:assert/strict";

import { launchApp, ORIGIN, keepEvidence } from "./app.mjs";

// A failure's screenshot and overlays, for the stable gate's artifact (`keepEvidence`).
afterEach(async (t) => {
  if (t.passed === false && app?.browser) await keepEvidence(app.browser, `card-families-${t.name}`);
});

const FAMILIES = ["si5", "si6", "si8", "si9", "si10", "si11", "pcard", "siac"];
const COURSES = { A: ["31", "32", "33", "34", "35"], B: ["33", "34", "35", "36"], C: ["40", "41", "42", "43"] };

/** The family a card number is in — `steel_si::card::CardFamily::from_number`, the parts used here. */
function familyOf(n) {
  if (n >= 1 && n <= 65_000) return "si5";
  if (n >= 500_000 && n <= 999_999) return "si6";
  if (n >= 1_000_000 && n <= 1_999_999) return "si9";
  if (n >= 2_000_000 && n <= 2_999_999) return "si8";
  if (n >= 4_000_000 && n <= 4_999_999) return "pcard";
  if (n >= 7_000_000 && n <= 7_999_999) return "si10";
  if (n >= 8_000_000 && n <= 8_999_999) return "siac";
  if (n >= 9_000_000 && n <= 9_999_999) return "si11";
  return "other";
}

let app;
let slug;
let byName;

const api = async (method, path, body) => {
  const response = await fetch(`${ORIGIN}${path}`, {
    method,
    headers: { "content-type": "application/json" },
    body: body ? JSON.stringify(body) : undefined,
  });
  const text = await response.text();
  assert.ok(response.ok, `${method} ${path}: ${response.status} ${text.slice(0, 200)}`);
  return text ? JSON.parse(text) : null;
};
const reads = async () => api("GET", `/api/events/${slug}/readouts`);
const history = () => app.browser.execute((key) => JSON.parse(localStorage.getItem(key) ?? "[]"), `steel.inventedHistory:${slug}`);

before(async () => {
  app = await launchApp();
  // A race of this machine's own, made by its operator over loopback — no account, no cloud.
  const today = new Date().toISOString().slice(0, 10);
  const event = await api("POST", "/api/events", {
    name: "Card families (deletable)",
    demo: true,
    local_only: true,
    schema: {
      plugin_id: "multiday",
      schema_id: "individual",
      config: { start_date: today, cards_tied: false, several_categories: true },
    },
  });
  slug = event.slug;
  const data = (collection) => `/api/events/${slug}/plugins/multiday/data/${collection}`;
  const [stage] = await api("GET", data("stages"));
  const classes = {};
  for (const [position, name] of ["A", "B", "C"].entries()) {
    classes[name] = (await api("POST", data("categories"), { name, position: position + 1, free_start: true, sex: "B" })).id;
  }
  for (const [number, name] of ["A", "B", "C"].entries()) {
    await api("POST", data("courses"), { number: number + 1, category_ids: [classes[name]], controls: COURSES[name], stage_id: stage.id });
  }
  // Enough runners for every read below to be somebody's first.
  byName = new Map();
  const first = ["Anna", "Bence", "Csilla", "Dénes", "Emese", "Ferenc", "Gréta", "Huba"];
  for (const [i, last] of ["Erdei", "Patak", "Mező", "Völgy", "Domb", "Liget", "Forrás", "Bérc"].entries()) {
    for (const name of ["A", "B", "C"]) {
      const person = { last_name: `${last}${name}`, first_name: first[i], club: "Teszt SE", category_id: classes[name] };
      const made = await api("POST", data("competitors"), { ...person, name: `${person.last_name} ${person.first_name}` });
      byName.set(`${person.last_name} ${person.first_name}`, { id: made.id, course: COURSES[name] });
    }
  }
});

after(async () => {
  await app?.close();
});

/** Opens the race with the demo station chosen and set to invent `family`. */
async function useFamily(family) {
  const { browser } = app;
  await browser.url(`${ORIGIN}/`);
  await browser.execute(
    (key, family) => {
      const held = JSON.parse(localStorage.getItem(key) ?? "null");
      localStorage.setItem(
        key,
        JSON.stringify({
          selected: true,
          running: false,
          settings: { minSeconds: 7, maxSeconds: 15, correctPercent: 95, borrowedPercent: 5, format: {}, startEarlyPercent: 5, startLatePercent: 10, startAbsentPercent: 5, startWrongCardPercent: 3, startedOnly: false, ...(held?.settings ?? {}), cardFamily: family },
        }),
      );
    },
    `steel.invented-station:${slug}`,
    family,
  );
  await browser.url(`${ORIGIN}/events/${slug}/stage/home`);
  // Patience, and one reload: on the stable gate's build machine the Linux window now and then
  // stops answering for a few minutes and then carries on — a different family each run, the
  // ones after it fine — which failed whole releases on a stall rather than on anything built.
  const demo = await browser.$('button[aria-label="Hibátlan futam beolvasása"]');
  try {
    await demo.waitForClickable({ timeout: 30_000 });
  } catch {
    await browser.url(`${ORIGIN}/events/${slug}/stage/home`);
    await demo.waitForClickable({ timeout: 180_000 });
  }
}

/** Presses a demo button and answers "whose run?" with the runner the station says it was. */
async function readAndAssign(button) {
  const { browser } = app;
  const before = (await history()).length;
  await (await browser.$(`button[aria-label="${button}"]`)).click();
  await browser.waitUntil(async () => (await history()).length > before, { timeout: 20_000, timeoutMsg: "the demo station made no card" });
  const meant = (await history())[0];
  const picker = await browser.$("button=Válassz versenyzőt…");
  await picker.waitForClickable({ timeout: 20_000 });
  // The picker is a popover with a search box over a list of buttons (`ValuePicker`). Opened
  // until its search box shows: a click while the dialog is still opening lands elsewhere.
  const search = await browser.$("[data-radix-popper-content-wrapper] input");
  await browser.waitUntil(
    async () => {
      if (!(await search.isExisting())) await picker.click();
      await browser.pause(300);
      return search.isExisting();
    },
    { timeout: 10_000, timeoutMsg: "the runner list never opened" },
  );
  // Typed, as somebody at the desk would, and the one name the list narrows to taken.
  await search.setValue(meant.competitorName);
  // The first of them: a runner entered in two rounds is in the list once for each.
  const row = await browser.$(`(//*[@data-radix-popper-content-wrapper]//button[contains(normalize-space(.), "${meant.competitorName}")])[1]`);
  await row.waitForClickable({ timeout: 10_000, timeoutMsg: `${meant.competitorName} is not in the list` });
  await row.click();
  // Enabled once the choice has landed, and moved: the dialog grows with it. A run on another
  // class's course — the demo makes those where a round allows several classes — enters the
  // runner in that class as it assigns, and the button says so.
  const assign = await browser.$("//button[normalize-space(.)='Hozzárendelés' or normalize-space(.)='Felvesz és hozzárendel']");
  await assign.waitForClickable({ timeout: 10_000 });
  await assign.click();
  await browser.waitUntil(async () => !(await (await browser.$("[role=dialog]")).isExisting()), { timeout: 15_000, timeoutMsg: "the dialog stayed open" });
  return meant;
}

/** The stored read of `card`, waiting for it to arrive. */
async function storedRead(card) {
  let found;
  await app.browser.waitUntil(
    async () => {
      found = (await reads()).find((r) => String(r.card_number) === String(card));
      return Boolean(found);
    },
    { timeout: 20_000, timeoutMsg: `no read of card ${card} was stored` },
  );
  return found;
}

const controlsOf = (read) => read.punches.map((p) => p.control).filter((c) => c !== "START" && c !== "FINISH" && c !== "CHECK" && c !== "CLEAR");

/** The course a run was made on: its class's, which with several classes a round need not be the runner's own. */
const courseOf = (meant) => COURSES[meant.categoryName] ?? byName.get(meant.competitorName).course;

for (const family of FAMILIES) {
  test(`${family}: a clean run is read from the card's own memory, and assigned`, async () => {
    await useFamily(family);
    const meant = await readAndAssign("Hibátlan futam beolvasása");
    assert.equal(familyOf(Number(meant.cardNumber)), family, `the station invented ${meant.cardNumber}, not a ${family}`);
    const read = await storedRead(meant.cardNumber);
    assert.deepEqual(controlsOf(read), courseOf(meant), "the controls read off the card are not the course");
    const times = read.punches.map((p) => p.timestamp);
    assert.deepEqual([...times].sort((a, b) => a - b), times, "the times are not in order");
    assert.ok(read.punches.some((p) => p.control === "START") && read.punches.some((p) => p.control === "FINISH"), "start or finish missing");
  });

  test(`${family}: the same card read again is the same read`, async () => {
    const count = (await reads()).length;
    await (await app.browser.$('button[aria-label="Utolsó dugóka újbóli beolvasása"]')).click();
    await app.browser.pause(4_000);
    assert.equal((await reads()).length, count, "a second read of an unchanged card made another run");
  });

  test(`${family}: a run that went wrong keeps what went wrong`, async () => {
    const meant = await readAndAssign("Hibás futam beolvasása");
    assert.equal(familyOf(Number(meant.cardNumber)), family);
    const read = await storedRead(meant.cardNumber);
    const course = courseOf(meant);
    const controls = controlsOf(read);
    if (meant.outcome === "empty_card") assert.equal(read.punches.length, 0, "an empty card came back with punches");
    else if (meant.outcome === "missing_control") assert.ok(course.some((c) => !controls.includes(c)), `no control missing: ${controls}`);
    else if (meant.outcome === "wrong_order") {
      assert.deepEqual([...controls].sort(), [...course].sort(), "not the course's controls");
      assert.notDeepEqual(controls, course, "the order is the course's");
    } else assert.fail(`unexpected outcome ${meant.outcome}`);
  });
}

test("an SI5 read moves twelve hours either way from the dialog, and no other card offers it", async () => {
  const { browser } = app;
  await useFamily("si5");
  const before = (await history()).length;
  await (await browser.$('button[aria-label="Hibátlan futam beolvasása"]')).click();
  await browser.waitUntil(async () => (await history()).length > before, { timeout: 20_000 });
  const meant = (await history())[0];
  const original = (await storedRead(meant.cardNumber)).punches.map((p) => p.timestamp);
  const times = async () => (await storedRead(meant.cardNumber)).punches.map((p) => p.timestamp);

  const forward = await browser.$("button=+12 óra");
  await forward.waitForClickable({ timeout: 20_000 });
  await forward.click();
  const later = original.map((t) => (t + 43_200) % 86_400);
  await browser.waitUntil(async () => JSON.stringify(await times()) === JSON.stringify(later), {
    timeout: 15_000,
    timeoutMsg: "the read did not move twelve hours forward",
  });
  await (await browser.$("button=−12 óra")).click();
  await browser.waitUntil(async () => JSON.stringify(await times()) === JSON.stringify(original), {
    timeout: 15_000,
    timeoutMsg: "the read did not move back",
  });
  await (await browser.$("button=Kihagyás")).click();

  // A SIAC carries its own AM/PM: the dialog for one has no such buttons.
  await useFamily("siac");
  const siac = (await history()).length;
  await (await browser.$('button[aria-label="Hibátlan futam beolvasása"]')).click();
  await browser.waitUntil(async () => (await history()).length > siac, { timeout: 20_000 });
  await (await browser.$("button=Válassz versenyzőt…")).waitForClickable({ timeout: 20_000 });
  assert.equal(await (await browser.$("button=+12 óra")).isExisting(), false, "a SIAC was offered the twelve-hour move");
  await (await browser.$("button=Kihagyás")).click();
});

test("the results page shows every assigned run", async () => {
  const { browser } = app;
  await browser.url(`${ORIGIN}/events/${slug}/stage/results`);
  const assigned = [...new Set((await history()).map((h) => h.competitorName))];
  await browser.waitUntil(
    async () => {
      const text = await browser.execute(() => document.body.innerText);
      return assigned.every((name) => text.includes(name));
    },
    { timeout: 30_000, timeoutMsg: `the results page is missing some of: ${assigned.join(", ")}` },
  );
});
