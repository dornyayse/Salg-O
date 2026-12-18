// A long-lived desktop window for a hand-driven simulation: launches steel_app through
// tauri-driver as `app.mjs` does — but serving on every interface, so a browser on the venue
// network can reach it, synced with `STEEL_TEST_CLOUD`, with its data kept in `SIM_DIR` — and
// then holds the WebDriver session and takes commands over loopback HTTP:
//
//   POST /url      {url}              navigate the window
//   POST /execute  {script, args}     run `script` (a function body) in the window, return its value
//   POST /async    {script, args}     the same, awaiting a returned promise
//   POST /click    {selector}         click the first match
//   POST /shot     {path}             save a screenshot
//   GET  /where                       the window's URL and title
//   POST /quit                        end the session and stop the app
//
// Not a test: a harness for walking the app through a race by hand. docs/TESTING_THE_APP.md.
import { spawn } from "node:child_process";
import { mkdirSync, writeFileSync, chmodSync } from "node:fs";
import { createServer } from "node:http";
import { join } from "node:path";
import { remote } from "webdriverio";

const APP = process.env.STEEL_APP_BINARY ?? "/fast/app-target/debug/steel_app";
const CLOUD = process.env.STEEL_TEST_CLOUD ?? "https://steel.meshons.hu";
const DIR = process.env.SIM_DIR ?? "/fast/sim";
const PORT = Number(process.env.SIM_PORT ?? 4600);
const DISPLAY = process.env.DISPLAY ?? ":99";

mkdirSync(DIR, { recursive: true });
writeFileSync(join(DIR, "xdg-open"), `#!/bin/sh\nprintf '%s\\n' "$1" >> '${join(DIR, "opened.txt")}'\n`);
chmodSync(join(DIR, "xdg-open"), 0o755);
const env = {
  ...process.env,
  PATH: `${DIR}:${process.env.PATH}`,
  DISPLAY,
  LIBGL_ALWAYS_SOFTWARE: "1",
  WEBKIT_DISABLE_COMPOSITING_MODE: "1",
  WEBKIT_DISABLE_DMABUF_RENDERER: "1",
  STEEL_APP_ADDR: "0.0.0.0:1421",
  STEEL_APP_DB: join(DIR, "steel.redb"),
  XDG_DATA_HOME: join(DIR, "data"),
  XDG_CONFIG_HOME: join(DIR, "config"),
  XDG_CACHE_HOME: join(DIR, "cache"),
  RUST_LOG: "info",
};
const driver = spawn("dbus-run-session", ["--", "tauri-driver"], {
  env,
  cwd: DIR,
  stdio: ["ignore", "inherit", "inherit"],
  detached: true,
});
for (let i = 0; i < 100; i++) {
  const ok = await fetch("http://127.0.0.1:4444/status").then(() => true, () => false);
  if (ok) break;
  await new Promise((r) => setTimeout(r, 200));
}
const browser = await remote({
  hostname: "127.0.0.1",
  port: 4444,
  logLevel: "error",
  capabilities: {
    browserName: "wry",
    "wdio:enforceWebDriverClassic": true,
    "tauri:options": { application: APP, args: ["--cloud", CLOUD] },
  },
});
await browser.waitUntil(async () => (await browser.getUrl()).startsWith("http://localhost:1421/"), {
  timeout: 60_000,
  timeoutMsg: "the window never reached its own server",
});
console.log(`[sim] window up at ${await browser.getUrl()}; control on 127.0.0.1:${PORT}`);

const body = (req) =>
  new Promise((resolve) => {
    let data = "";
    req.on("data", (c) => (data += c));
    req.on("end", () => resolve(data ? JSON.parse(data) : {}));
  });
createServer(async (req, res) => {
  const send = (status, value) => {
    res.writeHead(status, { "content-type": "application/json" });
    res.end(JSON.stringify(value ?? null));
  };
  try {
    const input = req.method === "POST" ? await body(req) : {};
    switch (req.url) {
      case "/url":
        await browser.url(input.url);
        return send(200, await browser.getUrl());
      case "/execute":
        return send(200, await browser.execute(new Function(...(input.params ?? []), input.script), ...(input.args ?? [])));
      case "/async":
        return send(
          200,
          await browser.executeAsync(
            new Function(...(input.params ?? []), "done", `Promise.resolve((async () => { ${input.script} })()).then(done, (e) => done({ error: String(e) }));`),
            ...(input.args ?? []),
          ),
        );
      case "/click":
        await (await browser.$(input.selector)).click();
        return send(200, true);
      case "/shot":
        await browser.saveScreenshot(input.path);
        return send(200, input.path);
      case "/where":
        return send(200, { url: await browser.getUrl(), title: await browser.getTitle() });
      case "/quit":
        send(200, true);
        await browser.deleteSession().catch(() => {});
        try {
          process.kill(-driver.pid);
        } catch {
          // Gone.
        }
        process.exit(0);
      default:
        return send(404, "unknown");
    }
  } catch (error) {
    return send(500, String(error?.stack ?? error));
  }
}).listen(PORT, "127.0.0.1");
