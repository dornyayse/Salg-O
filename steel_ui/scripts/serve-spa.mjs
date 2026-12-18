// Serves the built SPA the way a real deployment does, so bugs that only exist in a build
// can be reproduced without deploying one.
//
// `vite preview` is not this. The bugs worth catching here are about the **prerendered
// shell**: one `index.html` is produced from `spa.maskPath` and then served for every URL,
// and the client hydrates that document whatever route it is actually opening. Anything
// that differs between the shell and the route — a different application bar, a different
// arrangement of Suspense boundaries — surfaces as a hydration mismatch, and none of it
// happens under `npm run dev`, where every route is rendered as itself.
//
// So: static files as they are, and the shell for everything else. Which is exactly what
// steel_app's rust-embed fallback and steel_online's `frontend::serve` both do.
//
//   npm run preview:spa            # build, then serve on 4173
//   npm run preview:spa -- --port 8099 --no-build
//
// Point a browser at http://127.0.0.1:4173/events/anything and watch the console: a clean
// load logs nothing, a mismatch logs React #418.

import { spawn } from "node:child_process";
import { createReadStream, existsSync, statSync } from "node:fs";
import { createServer } from "node:http";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const dist = path.join(root, "dist", "client");

const args = process.argv.slice(2);
const portArg = args.indexOf("--port");
const port = portArg === -1 ? 4173 : Number(args[portArg + 1]);
const build = !args.includes("--no-build");

if (build) {
  // The same build the deployment ships, prerendered shell and all.
  const code = await new Promise((resolve) => {
    const child = spawn(process.execPath, [path.join(root, "scripts", "build-spa.mjs")], {
      cwd: root,
      stdio: "inherit",
    });
    child.on("exit", (c) => resolve(c ?? 1));
  });
  if (code !== 0) process.exit(code);
}

if (!existsSync(path.join(dist, "index.html"))) {
  console.error(`serve-spa: no build at ${dist} — run without --no-build`);
  process.exit(1);
}

const TYPES = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".mjs": "text/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".json": "application/json; charset=utf-8",
  ".svg": "image/svg+xml",
  ".png": "image/png",
  ".jpg": "image/jpeg",
  ".webp": "image/webp",
  ".woff2": "font/woff2",
  ".ico": "image/x-icon",
};

createServer((req, res) => {
  const url = new URL(req.url ?? "/", "http://localhost");
  // `decodeURIComponent` then a containment check: a path is untrusted input even from a
  // browser on this machine, and `..` walking out of dist would serve the repository.
  const wanted = path.join(dist, decodeURIComponent(url.pathname));
  const file =
    wanted.startsWith(dist) && existsSync(wanted) && statSync(wanted).isFile()
      ? wanted
      : path.join(dist, "index.html");

  res.setHeader("Content-Type", TYPES[path.extname(file)] ?? "application/octet-stream");
  // Never cached. A preview whose whole purpose is comparing one build against the next
  // must not answer with the last one.
  res.setHeader("Cache-Control", "no-store");
  createReadStream(file).pipe(res);
}).listen(port, "127.0.0.1", () => {
  console.log(`serve-spa: http://127.0.0.1:${port} (shell fallback, no cache)`);
  console.log(`serve-spa: try /events/anything and watch the browser console`);
});
