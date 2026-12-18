#!/usr/bin/env node
/**
 * Keeps the prose from growing back.
 *
 * Three failures, all of which happened before this existed: a file header that restates a
 * document instead of pointing at it, a paragraph living in two places and drifting apart, and
 * the always-loaded context creeping up until every session pays for it before any work starts.
 *
 * Run with `npm run check:docs`. No test framework, matching the other checks here.
 */
import { readdir, readFile, stat } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

const repo = fileURLToPath(new URL("../..", import.meta.url));

let failures = 0;
const ok = (what) => console.log(`OK   ${what}`);
const fail = (what, detail) => {
  failures += 1;
  console.error(`FAIL ${what}${detail ? `\n     ${detail}` : ""}`);
};

/** Bytes of documentation every session loads before it has read a line of code. */
const ALWAYS_LOADED = ["CLAUDE.md", "docs/FRONTEND_ENVIRONMENTS.md"];
const ALWAYS_LOADED_CEILING = 30_000;

/** A crate's own CLAUDE.md, loaded whenever something under it is worked on. */
const PER_CRATE_CEILING = 30_000;

/** Lines any one comment block may run to before it is explaining rather than pointing. */
const BLOCK_BUDGET = 40;

const SKIP = new Set(["node_modules", "target", "dist", "dist-http", ".git", ".vite", "gen"]);

async function* sources(dir) {
  for (const entry of await readdir(dir, { withFileTypes: true })) {
    if (SKIP.has(entry.name)) continue;
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) yield* sources(full);
    else if (/\.(rs|ts|tsx)$/.test(entry.name) && !entry.name.endsWith(".gen.ts")) yield full;
  }
}

/** Every run of comment lines in a file, as `{ line, length }`. */
function commentBlocks(text) {
  const blocks = [];
  let start = null;
  let length = 0;
  text.split("\n").forEach((raw, i) => {
    const line = raw.trimStart();
    if (line.startsWith("//") || line.startsWith("*") || line.startsWith("/*")) {
      if (start === null) start = i;
      length += 1;
    } else {
      if (start !== null) blocks.push({ line: start + 1, length });
      start = null;
      length = 0;
    }
  });
  if (start !== null) blocks.push({ line: start + 1, length });
  return blocks;
}

async function checkBlocks() {
  const over = [];
  for (const dir of ["steel_ui/src", "steel_event/src", "steel_core/src", "steel_db/src",
                     "steel_app/src", "steel_formats/src", "steel_si/src", "steel_online/src"]) {
    const root = path.join(repo, dir);
    try { await stat(root); } catch { continue; }
    for await (const file of sources(root)) {
      for (const block of commentBlocks(await readFile(file, "utf8"))) {
        if (block.length > BLOCK_BUDGET) {
          over.push(`${path.relative(repo, file)}:${block.line} — ${block.length} lines`);
        }
      }
    }
  }
  if (over.length) {
    fail(
      `no comment block is longer than ${BLOCK_BUDGET} lines`,
      `${over.join("\n     ")}\n     A block this long is explaining something that belongs in docs/. ` +
        `Say what the code is, then point at the document.`,
    );
  } else {
    ok(`no comment block is longer than ${BLOCK_BUDGET} lines`);
  }
}

async function checkAlwaysLoaded() {
  let total = 0;
  for (const rel of ALWAYS_LOADED) total += (await readFile(path.join(repo, rel), "utf8")).length;
  if (total > ALWAYS_LOADED_CEILING) {
    fail(
      `always-loaded context is at most ${ALWAYS_LOADED_CEILING} bytes`,
      `${ALWAYS_LOADED.join(" + ")} = ${total} bytes. Every session pays this before it starts.`,
    );
  } else {
    ok(`always-loaded context is ${total} bytes, under ${ALWAYS_LOADED_CEILING}`);
  }
}

async function checkPerCrate() {
  const crates = (await readdir(repo, { withFileTypes: true }))
    .filter((e) => e.isDirectory() && e.name.startsWith("steel_"))
    .map((e) => path.join(repo, e.name, "CLAUDE.md"));
  const over = [];
  for (const file of crates) {
    let text;
    try { text = await readFile(file, "utf8"); } catch { continue; }
    if (text.length > PER_CRATE_CEILING) {
      over.push(`${path.relative(repo, file)} — ${text.length} bytes`);
    }
  }
  if (over.length) fail(`every crate CLAUDE.md is under ${PER_CRATE_CEILING} bytes`, over.join("\n     "));
  else ok(`every crate CLAUDE.md is under ${PER_CRATE_CEILING} bytes`);
}

/** Sentences long enough that two copies are a copy, not a coincidence. */
function sentences(text) {
  return text
    .replace(/```[\s\S]*?```/g, " ")
    .split(/(?<=[.!?])\s+|\n\s*\n/)
    .map((s) => s.replace(/[*_`>#|\-\s]+/g, " ").trim().toLowerCase())
    .filter((s) => s.split(" ").length >= 18);
}

async function checkNoDuplicatedProse() {
  const docs = path.join(repo, "docs");
  const known = new Map();
  for (const entry of await readdir(docs)) {
    if (!entry.endsWith(".md") || entry === "HISTORY.md") continue;
    for (const s of sentences(await readFile(path.join(docs, entry), "utf8"))) known.set(s, entry);
  }
  const hits = [];
  for (const dir of ["steel_ui/src", "steel_event/src", "steel_app/src", "steel_formats/src"]) {
    for await (const file of sources(path.join(repo, dir))) {
      const text = await readFile(file, "utf8");
      const commented = text
        .split("\n")
        .filter((l) => /^\s*(\/\/|\*|\/\*)/.test(l))
        .map((l) => l.replace(/^\s*(\/\/!?\/?|\*\/?|\/\*+)/, ""))
        .join("\n");
      for (const s of sentences(commented)) {
        if (known.has(s)) hits.push(`${path.relative(repo, file)} repeats docs/${known.get(s)}: "${s.slice(0, 70)}…"`);
      }
    }
  }
  if (hits.length) {
    fail("no docs paragraph is repeated verbatim in code", `${hits.join("\n     ")}\n     Two copies drift. Point at the document instead.`);
  } else {
    ok("no docs paragraph is repeated verbatim in code");
  }
}

await checkAlwaysLoaded();
await checkPerCrate();
await checkBlocks();
await checkNoDuplicatedProse();

if (failures) {
  console.error(`\n${failures} check${failures === 1 ? "" : "s"} failed.`);
  process.exit(1);
}
console.log("\nAll documentation checks passed.");
