#!/usr/bin/env node
/**
 * Every message the interface can show has a Hungarian one, and the compiled catalogues
 * match the source ones.
 *
 * Run with `npm run check:translations`.
 *
 * # What this catches, and why a person could not
 *
 * **There is no English fallback.** `removeDefaultMessage: true` in `vite.config.ts` strips
 * both the message and its description out of the emitted code, leaving the id alone — the
 * catalogue is not a translation *of* the bundle, it is the only copy of the words. So a
 * message missing from a catalogue does not degrade into English: react-intl runs out of
 * things to try and renders the **id**, and a button reads `0A+q79`.
 *
 * That is what twenty-eight strings of a sign-in flow did, in every language including
 * English. It is invisible in development, where the catalogues on disk are whatever the
 * last `npm run i18n` produced and usually current; it appears in a build made from a
 * checkout, which is every build anybody installs.
 *
 * The second half is quieter. The application does not read `lang/*.json`; it reads the
 * **compiled** catalogues under `src/compiled-lang/`, produced from them by `npm run i18n`.
 * Nothing in the build regenerates those, so a message can be added, committed, reviewed and
 * released while the files actually shipped still hold last month's. Both halves have to
 * agree, and both languages have to be complete — English is not the safe one here, it is
 * just another catalogue.
 *
 * The fix when this fails is `npm run i18n`, then translate whatever it names.
 */
import { execFileSync } from "node:child_process";
import { createRequire } from "node:module";
import { readFileSync, readdirSync, mkdtempSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const read = (path) => JSON.parse(readFileSync(path, "utf8"));

// Extracted fresh rather than trusting `lang/en.json`, which is itself generated: comparing
// two files that are both stale agrees perfectly and proves nothing.
const out = join(mkdtempSync(join(tmpdir(), "steel-i18n-")), "extracted.json");
// Run the extractor's own entry point under this Node rather than through `npx`. On
// Windows `npx` is `npx.cmd`, which `execFileSync` cannot find (no shell) and which Node
// 20+ refuses to spawn even when given the full name — so the check did not fail there,
// it crashed, on every Windows machine. Resolving the module works the same everywhere
// and skips a process.
const formatjs = createRequire(import.meta.url).resolve("@formatjs/cli/bin/formatjs");
execFileSync(
  process.execPath,
  [
    formatjs,
    "extract",
    "src/**/*.{ts,tsx}",
    "--ignore",
    "src/**/*.gen.ts",
    "--id-interpolation-pattern",
    "[sha512:contenthash:base64:6]",
    "--out-file",
    out,
  ],
  { stdio: ["ignore", "ignore", "inherit"] },
);

const inCode = read(out);
const hu = read("lang/hu.json");
const compiledHu = read("src/compiled-lang/hu.json");
const compiledEn = read("src/compiled-lang/en.json");

let failures = 0;
const fail = (what, detail) => {
  failures += 1;
  console.log(`FAIL ${what}`);
  for (const line of detail) console.log(`  ${line}`);
};

const untranslated = Object.keys(inCode).filter((id) => !(id in hu));
if (untranslated.length) {
  fail(`${untranslated.length} message(s) have no Hungarian`, [
    ...untranslated.slice(0, 20).map((id) => `${id}  ${inCode[id].defaultMessage}`),
    ...(untranslated.length > 20 ? [`… and ${untranslated.length - 20} more`] : []),
    "add them to lang/hu.json, then run: npm run i18n",
  ]);
} else {
  console.log(`OK   every message (${Object.keys(inCode).length}) has a Hungarian one`);
}

const stale = Object.keys(hu).filter((id) => !(id in inCode));
if (stale.length) {
  fail(`${stale.length} translation(s) are for messages no longer in the code`, [
    ...stale.slice(0, 10),
    "remove them from lang/hu.json, then run: npm run i18n",
  ]);
} else {
  console.log("OK   no translations left over from messages that are gone");
}

// The catalogues the application actually loads.
for (const [name, compiled, source] of [
  ["hu", compiledHu, hu],
  ["en", compiledEn, inCode],
]) {
  const missing = Object.keys(source).filter((id) => !(id in compiled));
  const extra = Object.keys(compiled).filter((id) => !(id in source));
  if (missing.length || extra.length) {
    fail(`src/compiled-lang/${name}.json does not match lang/${name}.json`, [
      `${missing.length} missing, ${extra.length} left over — this is the file that ships`,
      "run: npm run i18n",
    ]);
  } else {
    console.log(`OK   src/compiled-lang/${name}.json is current`);
  }
}

// **The formats' own catalogues**, which this extractor never sees: a format's screens say
// `t("Add class")`, keyed by the English text (`formats/catalog.ts`), and a key the catalogue
// lacks renders in English with nothing to say so. The shared screens in `formats/` are
// translated against multiday's catalogue under every format's own, as `catalog.ts` does.
// Only literal strings are found — a `t(variable)` holds text a format declared, which the
// server's manifest carries and this cannot read.
const filesUnder = (dir, deep) =>
  readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) return deep ? filesUnder(path, true) : [];
    return /\.tsx?$/.test(name) ? [path] : [];
  });
const literalT = /\bt\(\s*(["'])((?:\\.|(?!\1)[^\\])*)\1/g;
const said = (files) => {
  const found = new Map();
  for (const file of files) {
    for (const match of readFileSync(file, "utf8").matchAll(literalT)) {
      const text = match[2].replace(/\\(["'\\])/g, "$1");
      if (!found.has(text)) found.set(text, file);
    }
  }
  return found;
};
const shared = read("src/formats/multiday/lang/hu.json");
const sharedFiles = filesUnder("src/formats", false);
for (const format of readdirSync("src/formats").filter((name) => {
  try {
    return statSync(join("src/formats", name, "lang", "hu.json")).isFile();
  } catch {
    return false;
  }
})) {
  const catalogue = { ...shared, ...read(join("src/formats", format, "lang", "hu.json")) };
  const files = [...filesUnder(join("src/formats", format), true), ...sharedFiles];
  const missing = [...said(files)].filter(([text]) => !(text in catalogue));
  if (missing.length) {
    fail(`${missing.length} string(s) of the ${format} format's screens have no Hungarian`, [
      ...missing.slice(0, 20).map(([text, file]) => `${file}  ${text}`),
      ...(missing.length > 20 ? [`… and ${missing.length - 20} more`] : []),
      `add them to src/formats/${format}/lang/hu.json, keyed by the English text`,
    ]);
  } else {
    console.log(`OK   every string of the ${format} format's screens has a Hungarian one`);
  }
}

console.log(failures === 0 ? "\ntranslations are complete" : `\n${failures} problem(s)`);
process.exit(failures === 0 ? 0 : 1);
