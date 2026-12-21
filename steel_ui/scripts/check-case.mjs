#!/usr/bin/env node
/**
 * No two source files whose paths differ only by case or by extension-and-case
 * (`ClassMove.tsx` beside `classMove.ts`): on a Mac's or Windows' disk they are one module
 * name, and an import of one finds the other. Linux, where this is written and checked, does
 * not notice. Run with `npm run check:case`.
 */
import { readdirSync } from "node:fs";
import { join } from "node:path";

const seen = new Map();
let failures = 0;
const walk = (dir) => {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) {
      walk(path);
      continue;
    }
    const key = join(dir, entry.name.replace(/\.(d\.ts|tsx?|mjs|js)$/, "")).toLowerCase();
    const before = seen.get(key);
    // The same name with two extensions is one module too, case apart or not.
    if (before && before !== path && before.replace(/\.[^.]+$/, "") !== path.replace(/\.[^.]+$/, "")) {
      failures += 1;
      console.error(`FAIL ${before} and ${path} are one name where case does not count`);
    }
    seen.set(key, path);
  }
};
walk("src");
if (failures) process.exit(1);
console.log("OK   no two source files differ only by case");
