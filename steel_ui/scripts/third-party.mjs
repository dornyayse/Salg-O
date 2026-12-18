// The software Salg-O is built from, and the licences it comes under.
//
//   node scripts/third-party.mjs            checks public/third-party-licenses.txt lists exactly
//                                           what the two lockfiles hold (needs nothing installed)
//   node scripts/third-party.mjs --write    writes it, from the installed packages and the cargo
//                                           registry, and refuses a licence that is not allowed
//
// MIT, Apache-2.0 and BSD ask that their notice travels with what is distributed: the file is
// served by the cloud and embedded in the apps, and `/licenses` shows it.
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const ui = join(dirname(fileURLToPath(import.meta.url)), "..");
const root = join(ui, "..");
const OUT = join(ui, "public", "third-party-licenses.txt");

/** Licences a dependency may come under; of an `OR`, one is enough, of an `AND`, every one. */
const ALLOWED = /^(MIT|MIT-0|Apache-2\.0|Apache-2\.0 WITH LLVM-exception|BSD-2-Clause|BSD-3-Clause|0BSD|ISC|Zlib|Unicode-3\.0|Unicode-DFS-2016|CC0-1\.0|CC-BY-4\.0|Unlicense|BSL-1\.0|BlueOak-1\.0\.0|CDLA-Permissive-2\.0|Python-2\.0|OFL-1\.1|MPL-2\.0|OpenSSL)$/;
/** Packages whose own metadata does not say, read by hand. Tools only: none is distributed. */
const READ_BY_HAND = {
  "css-value@0.0.1": "MIT (its Readme)",
  "jsonify@0.0.1": "Public Domain",
};

const allowed = (expression) =>
  expression
    .replace(/[()]/g, " ")
    .split(/\s+OR\s+|\s*\/\s*/)
    .some((alternative) => alternative.split(/\s+AND\s+/).every((one) => ALLOWED.test(one.trim())));

/** `name version` of every crate from a registry in Cargo.lock: the workspace's own have no source. */
function crates() {
  const lock = readFileSync(join(root, "Cargo.lock"), "utf8");
  return [...lock.matchAll(/\[\[package\]\]\nname = "([^"]+)"\nversion = "([^"]+)"\nsource = /g)].map((m) => ({ name: m[1], version: m[2] }));
}

/** Every package of a lockfile, and whether it is only a tool. */
function npm(lockfile) {
  const packages = JSON.parse(readFileSync(lockfile, "utf8")).packages;
  return Object.entries(packages)
    .filter(([path]) => path)
    .map(([path, p]) => ({ path, name: path.replace(/^.*node_modules\//, ""), version: p.version, licence: p.license, tool: Boolean(p.dev || p.devOptional) }));
}

const key = (p) => `${p.name} ${p.version}`;
const shippedNpm = () => npm(join(ui, "package-lock.json")).filter((p) => !p.tool);
const listed = () => ({
  rust: [...new Set(crates().map(key))].sort(),
  npm: [...new Set(shippedNpm().map(key))].sort(),
});

function check() {
  if (!existsSync(OUT)) throw new Error("public/third-party-licenses.txt is missing: npm run third-party");
  const text = readFileSync(OUT, "utf8");
  const there = { rust: [], npm: [] };
  for (const [, kind, name, version] of text.matchAll(/^(rust|npm) {2}(\S+) (\S+) {2}/gm)) there[kind].push(`${name} ${version}`);
  const want = listed();
  const off = [];
  for (const kind of ["rust", "npm"]) {
    const have = new Set(there[kind]);
    for (const p of want[kind]) if (!have.has(p)) off.push(`missing ${kind} ${p}`);
    // One listed and no longer used is no fault: the public tree is built from fewer crates.
  }
  if (off.length) {
    console.error(`FAIL the licence list is not what the lockfiles hold (${off.length}):\n  ${off.slice(0, 12).join("\n  ")}\n     npm run third-party`);
    process.exit(1);
  }
  console.log(`OK   the licence list names all ${want.rust.length} crates and ${want.npm.length} packages`);
}

/** The licence files a package carries, each its own text. */
function texts(dir) {
  if (!existsSync(dir)) return [];
  return readdirSync(dir)
    .filter((f) => /^(licen[cs]e|copying|notice|unlicense|ofl)/i.test(f))
    .sort()
    .map((f) => {
      try {
        return readFileSync(join(dir, f), "utf8").replace(/\r\n/g, "\n").trim();
      } catch {
        return "";
      }
    })
    .filter(Boolean);
}

function write() {
  const refused = [];
  const judge = (kind, p, licence) => {
    const said = licence || READ_BY_HAND[`${p.name}@${p.version}`];
    if (!said || !(READ_BY_HAND[`${p.name}@${p.version}`] || allowed(said))) refused.push(`${kind} ${key(p)}: ${said ?? "no licence stated"}`);
    return said ?? "?";
  };

  // Rust: the licence from cargo's metadata, the text from the registry's copy of the crate.
  const meta = JSON.parse(execFileSync("cargo", ["metadata", "--format-version", "1", "--offline"], { cwd: root, maxBuffer: 1 << 28 }));
  const rust = meta.packages
    .filter((p) => p.source)
    .map((p) => ({ name: p.name, version: p.version, licence: judge("rust", p, p.license), text: texts(dirname(p.manifest_path)) }));
  const inLock = new Set(crates().map(key));
  const offLock = rust.filter((p) => !inLock.has(key(p)));
  if (offLock.length || rust.length !== inLock.size) throw new Error(`cargo metadata and Cargo.lock disagree: ${offLock.map(key).slice(0, 5)}`);

  // npm: what the frontend is built from goes in the list; the tools are only judged.
  for (const lock of [join(ui, "package-lock.json"), join(root, "apptest", "package-lock.json")]) {
    for (const p of npm(lock).filter((p) => p.tool)) judge("npm (tool)", p, p.licence);
  }
  const seen = new Set();
  const packages = shippedNpm()
    .filter((p) => !seen.has(key(p)) && seen.add(key(p)))
    .map((p) => ({ name: p.name, version: p.version, licence: judge("npm", p, p.licence), text: texts(join(ui, p.path)) }));

  if (refused.length) {
    console.error(`FAIL licences not allowed (${refused.length}):\n  ${refused.join("\n  ")}`);
    process.exit(1);
  }

  // One copy of each text, with everything that comes under it.
  const byText = new Map();
  const without = [];
  const all = [...rust.map((p) => ({ ...p, kind: "rust" })), ...packages.map((p) => ({ ...p, kind: "npm" }))];
  for (const p of all) {
    if (!p.text.length) without.push(p);
    // A file at a time: the Apache licence is one text however many crates carry it.
    for (const text of p.text) {
      const id = createHash("sha256").update(text.replace(/\s+/g, " ")).digest("hex");
      if (!byText.has(id)) byText.set(id, { text, of: [] });
      byText.get(id).of.push(key(p));
    }
  }
  const line = (p) => `${p.kind}  ${p.name} ${p.version}  ${p.licence}`;
  const out = [
    "Third-party software in Salg-O",
    "",
    "Salg-O is built from the open-source packages below. Each is the work of its authors and",
    "is used under the licence named beside it; the licence texts follow the list.",
    "Salg-O itself is under the MIT licence.",
    "",
    "== Packages ==",
    "",
    ...all.sort((a, b) => a.kind.localeCompare(b.kind) || a.name.localeCompare(b.name) || a.version.localeCompare(b.version)).map(line),
    "",
    "== Licence texts ==",
    ...[...byText.values()].sort((a, b) => b.of.length - a.of.length).flatMap(({ text, of }) => ["", "-".repeat(78), of.sort().join(", "), "-".repeat(78), "", text]),
    "",
    "-".repeat(78),
    "Packages that carry no licence file, under the licence each declares:",
    without.map(key).sort().join(", "),
    "",
  ].join("\n");
  writeFileSync(OUT, out);
  console.log(`wrote ${rust.length} crates and ${packages.length} packages, ${byText.size} texts, ${(out.length / 1024).toFixed(0)} KB; ${without.length} without a licence file`);
}

if (process.argv.includes("--write")) write();
else check();
