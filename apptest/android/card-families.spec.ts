// Every SI card family a station reads, through the whole readout on the APK — the counterpart of
// `desktop/card-families.test.mjs`: the demo station invents the card as each family, the page
// reads it from that family's memory layout, the desk says whose run it was, and the stored read
// must carry what was meant. A race of the phone's own, shaped like a Mátrix one.
import { _android, type AndroidDevice, type Page } from "playwright";
import { expect, test } from "@playwright/test";

const PACKAGE = "hu.dornyayse.steel";
const ORIGIN = "http://localhost:1421";
const FAMILIES = ["si5", "si6", "si8", "si9", "si10", "si11", "pcard", "siac"];
const COURSES: Record<string, string[]> = { A: ["31", "32", "33", "34", "35"], B: ["33", "34", "35", "36"], C: ["40", "41", "42", "43"] };

function familyOf(n: number): string {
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

type Meant = { cardNumber: string; competitorName: string; categoryName?: string | null; outcome: string };
type Read = { card_number: string; punches: { control: string; timestamp: number }[] };

let device: AndroidDevice;
let page: Page;
let slug: string;
const courseOf = new Map<string, string[]>();

/** The phone's own server, asked from its own page — its operator, no account. */
async function api<T>(method: string, path: string, body?: unknown): Promise<T> {
  const answer = await page.evaluate(
    async ([method, path, body]) => {
      const response = await fetch(path as string, {
        method: method as string,
        headers: { "content-type": "application/json" },
        body: body ? JSON.stringify(body) : undefined,
      });
      return { ok: response.ok, status: response.status, text: await response.text() };
    },
    [method, path, body] as const,
  );
  expect(answer.ok, `${method} ${path}: ${answer.status} ${answer.text.slice(0, 200)}`).toBe(true);
  return (answer.text ? JSON.parse(answer.text) : null) as T;
}

const reads = () => api<Read[]>("GET", `/api/events/${slug}/readouts`);
const history = () => page.evaluate((key) => JSON.parse(localStorage.getItem(key) ?? "[]") as Meant[], `steel.inventedHistory:${slug}`);

test.beforeAll(async () => {
  test.setTimeout(240_000);
  const wanted = process.env.STEEL_TEST_DEVICE;
  const devices = (await _android.devices()).filter((d) => !wanted || d.serial() === wanted);
  test.skip(devices.length === 0, wanted ? `no device ${wanted} on adb` : "no emulator or phone on adb");
  device = devices[0];
  await device.shell(`am force-stop ${PACKAGE}`);
  await device.shell(`monkey -p ${PACKAGE} -c android.intent.category.LAUNCHER 1`);
  page = await (await device.webView({ pkg: PACKAGE }, { timeout: 90_000 })).page();
  await expect.poll(() => page.url(), { timeout: 60_000 }).toMatch(/^http:\/\/localhost:1421\//);

  const today = new Date().toISOString().slice(0, 10);
  const event = await api<{ slug: string }>("POST", "/api/events", {
    name: "Card families (deletable)",
    demo: true,
    local_only: true,
    schema: { plugin_id: "multiday", schema_id: "individual", config: { start_date: today, cards_tied: false, several_categories: true } },
  });
  slug = event.slug;
  const data = (collection: string) => `/api/events/${slug}/plugins/multiday/data/${collection}`;
  const [stage] = await api<{ id: string }[]>("GET", data("stages"));
  const classes: Record<string, string> = {};
  for (const [position, name] of ["A", "B", "C"].entries()) {
    classes[name] = (await api<{ id: string }>("POST", data("categories"), { name, position: position + 1, free_start: true, sex: "B" })).id;
  }
  for (const [number, name] of ["A", "B", "C"].entries()) {
    await api("POST", data("courses"), { number: number + 1, category_ids: [classes[name]], controls: COURSES[name], stage_id: stage.id });
  }
  const first = ["Anna", "Bence", "Csilla", "Dénes", "Emese", "Ferenc", "Gréta", "Huba"];
  for (const [i, last] of ["Erdei", "Patak", "Mező", "Völgy", "Domb", "Liget", "Forrás", "Bérc"].entries()) {
    for (const name of ["A", "B", "C"]) {
      const full = `${last}${name} ${first[i]}`;
      await api("POST", data("competitors"), { last_name: `${last}${name}`, first_name: first[i], name: full, club: "Teszt SE", category_id: classes[name] });
      courseOf.set(full, COURSES[name]);
    }
  }
});

test.afterAll(async () => {
  await device?.close();
});

/** Opens the race with the demo station chosen and set to invent `family`. */
async function useFamily(family: string) {
  await page.evaluate(
    ([key, family]) => {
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
    [`steel.invented-station:${slug}`, family] as const,
  );
  await page.goto(`${ORIGIN}/events/${slug}/stage/home`);
  await expect(page.getByRole("button", { name: "Hibátlan futam beolvasása" })).toBeVisible({ timeout: 30_000 });
}

/** Presses a demo button and answers "whose run?" with the runner the station says it was. */
async function readAndAssign(button: string): Promise<Meant> {
  const before = (await history()).length;
  await page.getByRole("button", { name: button }).click();
  await expect.poll(async () => (await history()).length, { timeout: 20_000 }).toBeGreaterThan(before);
  const meant = (await history())[0];
  const search = page.locator("[data-radix-popper-content-wrapper] input");
  await expect(async () => {
    if (!(await search.count())) await page.getByRole("button", { name: "Válassz versenyzőt…" }).click();
    await expect(search).toBeVisible({ timeout: 1_000 });
  }).toPass({ timeout: 15_000 });
  await search.fill(meant.competitorName);
  // The first of them: a runner entered again in another class by an earlier run is listed
  // once per entry, and either is the same person.
  await page.locator("[data-radix-popper-content-wrapper] button", { hasText: meant.competitorName }).first().click();
  // A run on another class's course — the demo makes those where a round allows several
  // classes — enters the runner in that class as it assigns, and the button says so.
  await page.getByRole("button", { name: /^(Hozzárendelés|Felvesz és hozzárendel)$/ }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0, { timeout: 15_000 });
  return meant;
}

async function storedRead(card: string): Promise<Read> {
  let found: Read | undefined;
  await expect
    .poll(async () => {
      found = (await reads()).find((r) => String(r.card_number) === String(card));
      return Boolean(found);
    }, { timeout: 20_000 })
    .toBe(true);
  return found!;
}

/** The course a run was made on: its class's, which with several classes a round need not be the runner's own. */
const runCourse = (meant: Meant) => (meant.categoryName && COURSES[meant.categoryName]) || courseOf.get(meant.competitorName);

const controlsOf = (read: Read) => read.punches.map((p) => p.control).filter((c) => !["START", "FINISH", "CHECK", "CLEAR"].includes(c));

for (const family of FAMILIES) {
  test(`${family}: clean, again, and a run that went wrong`, async () => {
    await useFamily(family);

    const clean = await readAndAssign("Hibátlan futam beolvasása");
    expect(familyOf(Number(clean.cardNumber))).toBe(family);
    const read = await storedRead(clean.cardNumber);
    expect(controlsOf(read)).toEqual(runCourse(clean));

    const count = (await reads()).length;
    await page.getByRole("button", { name: "Utolsó dugóka újbóli beolvasása" }).click();
    await page.waitForTimeout(4_000);
    expect((await reads()).length, "a second read of an unchanged card made another run").toBe(count);

    const wrong = await readAndAssign("Hibás futam beolvasása");
    expect(familyOf(Number(wrong.cardNumber))).toBe(family);
    const bad = await storedRead(wrong.cardNumber);
    const course = runCourse(wrong)!;
    const controls = controlsOf(bad);
    if (wrong.outcome === "empty_card") expect(bad.punches).toHaveLength(0);
    else if (wrong.outcome === "missing_control") expect(course.some((c) => !controls.includes(c))).toBe(true);
    else if (wrong.outcome === "wrong_order") {
      expect([...controls].sort()).toEqual([...course].sort());
      expect(controls).not.toEqual(course);
    } else throw new Error(`unexpected outcome ${wrong.outcome}`);
  });
}
