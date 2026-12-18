// SPA build for steel_app (Tauri).
//
// Runs twice, once per environment: `--mode spa` for the desktop window (APP, into
// dist/client) and `--mode spa-http` for a browser on the venue network (APP_HTTP, into
// dist/client-http). Pass `http` as the first argument for the second. Same code, one
// constant different — see the header of vite.config.ts.
//
// Wraps `vite build --mode spa` because Start's SPA mode does not terminate: it
// prerenders the shell by booting a preview server, and that server's handles keep
// Node's event loop alive after the output is written. The CLI prints
// "Prerendered 1 pages" and then hangs forever, which would hang `cargo tauri build`
// (this runs as `beforeBuildCommand`) and the CI job with it.
//
// Driving Vite's Node `build()` API instead does not help — the prerender never runs
// on that path — so this spawns the real CLI, waits for the prerendered shell to appear
// on disk, then stops the child.

import { spawn } from "node:child_process";
import { mkdir, readFile, rename, rm } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const http = process.argv[2] === "http";
const mode = http ? "spa-http" : "spa";
const shell = path.join(root, "dist", "client", "index.html");
/** Where the finished directory is moved to, for the http build. */
const moveTo = http ? path.join(root, "dist-http", "client") : null;

// Remove the previous shell before starting. The wait below is "does this file exist
// and look complete", which a leftover from an earlier build answers immediately — so
// without this the script can declare success and kill vite before it has written
// anything, and `cargo tauri build` would embed the *last* build's frontend.
await rm(shell, { force: true });

/** How long to wait for the prerendered shell before giving up. */
const TIMEOUT_MS = 300_000;
const POLL_MS = 200;

// Spawn vite's bin with the current Node rather than going through `npx`, which needs
// a shell on Windows and resolves slowly enough to be worth avoiding.
const viteBin = fileURLToPath(new URL("../node_modules/vite/bin/vite.js", import.meta.url));
const child = spawn(process.execPath, [viteBin, "build", "--mode", mode], {
  cwd: root,
  stdio: "inherit",
});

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
    console.error(`build-spa(${mode}): vite exited with code ${code}`);
    process.exit(code);
  }

  try {
    // Wait for a *complete* document, not merely an existing path: the file appears as
    // soon as the prerender starts writing, and killing vite at that moment would leave
    // a truncated shell behind.
    const html = await readFile(shell, "utf8");
    if (!html.includes("</html>")) {
      throw new Error("shell still being written");
    }
    console.log(`build-spa(${mode}): prerendered shell at ${path.relative(root, shell)}`);
    if (moveTo) {
      // Killed first: the move has to happen after vite has stopped writing.
      child.kill("SIGTERM");
      await new Promise((resolve) => setTimeout(resolve, 500));
      await rm(moveTo, { recursive: true, force: true });
      await mkdir(path.dirname(moveTo), { recursive: true });
      await rename(path.join(root, "dist", "client"), moveTo);
      console.log(`build-spa(${mode}): moved to ${path.relative(root, moveTo)}`);
    }
    finish(0);
  } catch {
    if (Date.now() > deadline) {
      console.error(`build-spa(${mode}): timed out waiting for ${shell}`);
      finish(1);
    }
    await new Promise((resolve) => setTimeout(resolve, POLL_MS));
  }
}
