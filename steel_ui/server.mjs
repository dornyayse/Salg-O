// Production SSR server for steel_online.
//
// `npm run build` emits a fetch handler at dist/server/server.js — it renders routes but
// does not bind a port, and does not serve the client bundle. This entry supplies both:
// static assets from dist/client first, then the Start handler for everything else, so
// every route arrives as server-rendered HTML and is indexable.
//
// steel_online (Rust) keeps serving /api/*; this process is the frontend tier in front
// of it. Point it at the API with VITE_ONLINE_API_BASE_URL at build time.
//
//   node server.mjs            # PORT=3000 by default
//   PORT=8080 node server.mjs

import { serve } from "srvx";
import { serveStatic } from "srvx/static";

import handler from "./dist/server/server.js";

const port = Number(process.env.PORT ?? 3000);
const hostname = process.env.HOST ?? "0.0.0.0";

const server = serve({
  port,
  hostname,
  // Hashed asset filenames are immutable, so they are safe to cache hard; the
  // middleware falls through to the SSR handler when no file matches.
  middleware: [serveStatic({ dir: "./dist/client" })],
  fetch: handler.fetch,
});

await server.ready();
console.log(`steel_ui SSR listening on http://${hostname}:${port}`);
