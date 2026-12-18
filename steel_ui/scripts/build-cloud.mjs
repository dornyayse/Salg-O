// Cloud build for steel_online (`npm run build`).
//
// Wraps `vite build` for the same reason `build-spa.mjs` wraps `vite build --mode spa`, and
// it is worth stating plainly because it costs a day every time somebody meets it fresh:
//
//   **Start's prerender never terminates.** It renders pages by booting a preview server,
//   and that server's handles keep Node's event loop alive after the output is written. The
//   CLI writes every file, prints its summary, and then sits there for ever.
//
// So a build that prerenders anything cannot be the last thing in a script that waits for
// it. Locally it looks like a slow build. In CI it looks like nothing at all: the job holds
// a runner until the workflow's timeout, having produced a complete and correct `dist/`
// twenty minutes earlier. That is exactly what it did to a production deployment, which had
// to be cancelled by hand.
//
// The SPA build hit this first and solved it by waiting for its one output file and then
// stopping the child. This does the same for the several files the cloud build prerenders —
// see `src/lib/serverRendered.ts` for which pages those are and why only those.
//
// Why not simply stop prerendering: the whole point of the cloud build is that those pages
// exist as real HTML, because what steel_online served before was a header and an empty
// `<main>` to anything that does not run JavaScript.

import { spawn } from "node:child_process";
import { readFile, rm } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const clientDir = path.join(root, "dist", "client");

/**
 * The pages this build prerenders, as the paths they are written to.
 *
 * Repeated from `src/lib/serverRendered.ts` rather than imported: this is a `.mjs` script
 * and that is TypeScript, and a build wrapper is the wrong place to introduce a transpile
 * step. Kept in step by `npm run check:prerender`, which fails if the two lists disagree —
 * because the failure otherwise is quiet in both directions. A page listed there and not
 * here is one vite may still be writing when this stops it, and the server would then serve
 * half a document; a page here and not there is a wait that ends in a timeout.
 */
const expected = ["index.html", "privacy/index.html", "terms/index.html", "delete-account/index.html", "rules/index.html", "_shell.html"].map(
  (file) => path.join(clientDir, file),
);

/** How long to wait for the prerendered pages before giving up. */
const TIMEOUT_MS = 600_000;
const POLL_MS = 250;

// **The previous build's pages have to go first.**
//
// What this script waits for is the prerendered files appearing. If they are already there
// — from any earlier build — the very first poll, 250ms in, finds all three complete and
// stops vite before it has written a byte. The script then prints the three success lines
// it always prints and exits 0, having done nothing at all.
//
// CI never sees it: a fresh checkout and `npm ci` have no `dist/`, so the first build is
// always the clean case. Every build after the first one on a machine that keeps its
// working tree is the broken case, silently. It shipped a deployment serving the *desktop
// app's* shell — thirty-four characters of text to anything without JavaScript, which is
// the exact failure the deploy workflow's own comment describes at length — because the
// stale `dist/client` sitting there had been left by `build:spa`.
//
// Removing the directory rather than recording mtimes and comparing: the wait below is for
// "these files exist and are complete", and the only way to make that mean *this* build is
// for them not to exist when it starts.
await rm(clientDir, { recursive: true, force: true });

const viteBin = fileURLToPath(new URL("../node_modules/vite/bin/vite.js", import.meta.url));
const child = spawn(process.execPath, [viteBin, "build"], { cwd: root, stdio: "inherit" });

/** Resolves with the child's exit code if it terminates on its own. */
const exited = new Promise((resolve) => child.on("exit", (code) => resolve(code ?? 1)));

function finish(code) {
  if (!child.killed) {
    child.kill("SIGTERM");
  }
  process.exit(code);
}

const deadline = Date.now() + TIMEOUT_MS;
for (;;) {
  // If vite failed, surface that rather than waiting out the timeout.
  const code = await Promise.race([exited, Promise.resolve(undefined)]);
  if (code !== undefined && code !== 0) {
    console.error(`build-cloud: vite exited with code ${code}`);
    process.exit(code);
  }

  try {
    // Every page, and each one *complete*. A file appears as soon as the prerender starts
    // writing it, and stopping vite at that moment leaves a truncated document behind —
    // which would be served, by a server that has no way to know it is half a page.
    for (const file of expected) {
      const html = await readFile(file, "utf8");
      if (!html.includes("</html>")) {
        throw new Error(`${file} still being written`);
      }
    }
    for (const file of expected) {
      console.log(`build-cloud: prerendered ${path.relative(clientDir, file)}`);
    }
    finish(0);
  } catch {
    if (Date.now() > deadline) {
      console.error("build-cloud: timed out waiting for the prerendered pages");
      finish(1);
    }
    await new Promise((resolve) => setTimeout(resolve, POLL_MS));
  }
}
