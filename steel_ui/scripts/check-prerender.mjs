#!/usr/bin/env node
/**
 * The pages the cloud build prerenders are named in two places. They must agree.
 *
 * Run with `npm run check:prerender`.
 *
 * `src/lib/serverRendered.ts` is the source of truth: the Vite config filters on it and the
 * root component decides from it whether to render the outlet on the first pass.
 * `scripts/build-cloud.mjs` repeats it, because that is a `.mjs` build wrapper and cannot
 * import TypeScript without a transpile step nobody wants in a build wrapper.
 *
 * # Why a check rather than trusting whoever edits it
 *
 * Both directions fail quietly, which is the only reason this file exists.
 *
 * A page in the config but not in the wrapper is a page vite may still be **half-written**
 * when the wrapper decides the build is finished and stops it — and a truncated document is
 * served by a server that has no way to know it is half a page.
 *
 * A page in the wrapper but not in the config is a file that is never produced, so the
 * wrapper waits out its ten-minute timeout and fails a build that had already succeeded.
 *
 * Neither says what is wrong. This says it in one line.
 */
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const read = (rel) => readFileSync(fileURLToPath(new URL(rel, import.meta.url)), "utf8");

/** The list in `serverRendered.ts`, as written. */
function declared() {
  const source = read("../src/lib/serverRendered.ts");
  const block = source.match(/SERVER_RENDERED_PATHS\s*=\s*\[([^\]]*)\]/);
  if (!block) throw new Error("could not find SERVER_RENDERED_PATHS in serverRendered.ts");
  return [...block[1].matchAll(/"([^"]+)"/g)].map((m) => m[1]);
}

/** The list in `build-cloud.mjs`, as the files it waits for. */
function waitedFor() {
  const source = read("./build-cloud.mjs");
  const block = source.match(/const expected = \[([^\]]*)\]/);
  if (!block) throw new Error("could not find the expected list in build-cloud.mjs");
  return [...block[1].matchAll(/"([^"]+)"/g)].map((m) => m[1]);
}

/** `/privacy` is written to `privacy/index.html`; `/` is written to `index.html`. */
const fileFor = (route) =>
  route === "/" ? "index.html" : `${route.replace(/^\//, "").replace(/\/$/, "")}/index.html`;

// Beside the pages, the shell every other address boots from (`spa` in vite.config.ts).
const expectedFiles = [...declared().map(fileFor), "_shell.html"].sort();
const actualFiles = [...waitedFor()].sort();

const missing = expectedFiles.filter((f) => !actualFiles.includes(f));
const extra = actualFiles.filter((f) => !expectedFiles.includes(f));

for (const file of missing) {
  console.error(`FAIL ${file} is prerendered but build-cloud.mjs does not wait for it`);
}
for (const file of extra) {
  console.error(`FAIL build-cloud.mjs waits for ${file}, which nothing prerenders`);
}

if (missing.length || extra.length) {
  console.error("\nthe two lists are in src/lib/serverRendered.ts and scripts/build-cloud.mjs");
  process.exit(1);
}

console.log(`OK   ${expectedFiles.length} prerendered pages, and the build waits for each`);
