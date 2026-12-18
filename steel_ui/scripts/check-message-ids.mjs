#!/usr/bin/env node
/**
 * Every message id the *built bundle* asks for exists in the catalogue it ships with.
 *
 * `check-translations.mjs` compares what `formatjs extract` finds in the source against
 * `lang/*.json`. That is a comparison between two things neither of which the browser
 * ever runs, and it is blind to the failure this catches: the extractor and the bundler
 * (`@formatjs/unplugin`, which rewrites each message to an id and strips the English)
 * computing **different ids for the same message**. When they disagree the page asks the
 * catalogue for an id that is not in it, react-intl falls back to printing the id, and a
 * user reads `gkOaIp` where a sentence should be.
 *
 * It is not hypothetical and it is not loud: six messages shipped this way — every one of
 * them with a plural in it, which is the shape the two tools hash differently. Nothing
 * failed, no test went red, and the only symptom was a six-character word on a screen.
 *
 * The fix, wherever this fails, is to give the message an **explicit `id`**. Both tools
 * use one verbatim, so there is nothing left for them to disagree about.
 *
 * Needs a build: run `npm run build:spa` first. Without one it says so and stops, rather
 * than passing on a bundle that is not there.
 */
import { readdirSync, readFileSync, existsSync } from "node:fs";
import { join } from "node:path";

const assets = "dist/client/assets";
if (!existsSync(assets)) {
  console.error(`no build to check (${assets} is missing) — run: npm run build:spa`);
  process.exit(2);
}

const catalogue = JSON.parse(readFileSync("src/compiled-lang/en.json", "utf8"));

const bundle = readdirSync(assets)
  .filter((file) => file.endsWith(".js"))
  .map((file) => readFileSync(join(assets, file), "utf8"))
  .join("\n");

/**
 * Whether the bundle asks for this id at a *call site*.
 *
 * Asked this way round — every catalogue entry is looked for, rather than every `{id:…}`
 * in the bundle being judged — because a bundle is full of `id` properties that are
 * nothing to do with messages: DOM ids, router ids, `add-${thing.id}`. Iterating the
 * catalogue asks only about ids that are certainly messages, so there is nothing to
 * guess and no list of exceptions to keep.
 *
 * The catalogue itself is bundled, so the id also appears as one of its own keys
 * (`aB3xY9:[{type:0,…}]`). Only the call-site shape counts: `{id:"aB3xY9"` or the
 * backtick the minifier uses in some chunks. Or the id given a name first (`C=\`aB3xY9\``),
 * which the React Compiler does to a message among values it keeps between renders.
 */
function isAskedFor(id) {
  return (
    bundle.includes("{id:`" + id + "`") ||
    bundle.includes('{id:"' + id + '"') ||
    bundle.includes("{id:'" + id + "'") ||
    bundle.includes("=`" + id + "`") ||
    bundle.includes('="' + id + '"')
  );
}

const unused = Object.keys(catalogue).filter((id) => !isAskedFor(id));

console.log(`OK   ${Object.keys(catalogue).length} messages in the catalogue`);
if (unused.length === 0) {
  console.log("OK   the bundle asks for every one of them by that id");
  console.log("\nmessage ids agree");
  process.exit(0);
}

console.error(`FAIL ${unused.length} message(s) the bundle never asks for by their catalogue id`);
for (const id of unused) console.error(`  ${id}`);
console.error("  the bundler hashed these differently, so they render as an id;");
console.error("  give each one an explicit `id` — both tools take that verbatim");
process.exit(1);
