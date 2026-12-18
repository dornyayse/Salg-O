import { readFileSync } from "node:fs";
import { fileURLToPath, URL } from "node:url";

import formatjsVite from "@formatjs/unplugin/vite";
import tailwindcss from "@tailwindcss/vite";
import { tanstackStart } from "@tanstack/react-start/plugin/vite";
import babel from "@rolldown/plugin-babel";
import react, { reactCompilerPreset } from "@vitejs/plugin-react";
import { defineConfig, type Plugin, type Rollup } from "vite";

import pkg from "./package.json" with { type: "json" };
import checker from "vite-plugin-checker";
import { SERVER_RENDERED_PATHS } from "./src/lib/serverRendered.ts";

// `@formatjs/unplugin` (unplugin v3) emits its `transform` hook in object form
// (`{ filter, handler }`), which Rollup-based Vite 6 does not apply — so it silently
// never runs. Normalize it to a plain function `transform` that honors the original
// include/exclude filter.
function formatjs(options: Parameters<typeof formatjsVite>[0]): Plugin {
  const plugin = formatjsVite(options) as Plugin & {
    transform: {
      filter?: { id?: { include?: RegExp; exclude?: RegExp } };
      handler: Plugin["transform"];
    };
  };
  const { handler, filter } = plugin.transform;
  const include = filter?.id?.include ?? /\.[jt]sx?(?:[?#].*)?$/;
  const exclude = filter?.id?.exclude ?? /node_modules/;
  const run = handler as unknown as (
    this: unknown,
    code: string,
    id: string,
  ) => { code: string; map?: Rollup.SourceMapInput } | undefined;
  return {
    ...plugin,
    transform(code, id) {
      if (exclude.test(id) || !include.test(id)) return null;
      // Strip any `?query`/`#hash` (e.g. TanStack Router's `?tsr-split=component`
      // virtual modules) so the underlying oxc parser still detects `.tsx` and parses
      // JSX. The generated message ids are content hashes, so the path doesn't matter.
      const cleanId = id.replace(/[?#].*$/, "");
      return run.call(this, code, cleanId) ?? null;
    },
  };
}

// One codebase, three build outputs — selected by Vite's `--mode`:
//
//   default      -> full SSR build for steel_online (`npm run build`). Emits
//                   dist/server/server.js, which renders every route on the server; that
//                   is what makes the site indexable. Environment: ONLINE.
//   `spa` mode   -> SPA build for the desktop app's own window (`npm run build:spa`).
//                   Start prerenders a static shell to dist/client/index.html and emits
//                   only client assets, so Tauri embeds them and serves them from the
//                   desktop binary with no Node runtime. Environment: APP.
//   `spa-http`   -> the same SPA, built for a *browser* pointed at that machine across
//                   the venue network (`npm run build:spa:http`), into dist/client-http.
//                   Environment: APP_HTTP.
//
// Why the third build exists, when it is the same machine serving it: the two are not the
// same page. Inside the window there is a Tauri bridge, a second window to open and a
// serial port the machine already holds; on a helper's phone there is none of that, and
// Firebase will not authorise the origin either. Deciding that at build time makes the
// answer a constant the bundler can fold — a feature that is off for APP_HTTP is not
// shipped to it — instead of a branch every call site re-derives.
//
// The one thing build time cannot settle is which of the two a *request* wants, because
// one binary serves both. steel_app picks by Host (the window is on localhost, a venue
// browser is on the LAN address) and `lib/environment.ts` reconciles the rare
// disagreement — see the note there.
//
// `--mode` rather than an env var because npm scripts run under cmd.exe on the Windows
// CI runner, where a `FOO=1 cmd` prefix is not valid shell.
//
// Start bundles the TanStack Router plugin (it generates `src/routeTree.gen.ts`), so
// `tanstackRouter` is no longer registered separately. It does *not* bundle a React
// plugin, so `react()` stays.
export default defineConfig(({ mode }) => {
  const httpMode = mode === "spa-http";
  const spaMode = mode === "spa" || httpMode;
  // Baked in, so `environment()` is a constant the bundler can fold and dead-code
  // eliminate around rather than a question asked at runtime.
  const steelEnv = httpMode ? "APP_HTTP" : spaMode ? "APP" : "ONLINE";

  return {
    plugins: [
      // react-intl message compilation. `enforce: "pre"` (built in) runs it before the
      // React/JSX transform. It auto-generates a stable `id` for every message from its
      // `defaultMessage` (+`description`), then strips both from the emitted code:
      // `description` is always removed, `defaultMessage` because `removeDefaultMessage`.
      formatjs({
        idInterpolationPattern: "[sha512:contenthash:base64:6]",
        removeDefaultMessage: true,
      }),
      tanstackStart({
        // No `autoCodeSplitting`: Start enables it unconditionally, unlike the bare
        // router plugin where it had to be opted into.
        // Prerender a static shell instead of emitting a server bundle. `maskPath` is the
        // route the shell is rendered from; every client route then boots from that one
        // HTML file, which is what steel_app's SPA fallback already expects.
        // `outputPath` overrides the default `_shell.html`: steel_app's rust-embed
        // fallback serves `index.html` for unknown paths, so the shell must use that name.
        ...(spaMode
          ? { spa: { enabled: true, maskPath: "/", prerender: { outputPath: "/index.html" } } }
          : {
              // The cloud build writes its public, static pages to disk with their content
              // in them. Everything else stays client-rendered, exactly as before.
              //
              // This is why: what steel_online served was a header and an empty `<main>` —
              // thirty-four characters of text — because the one prerendered document was
              // the shell and nothing else. That is invisible in a browser, which fills the
              // page in, and decisive to anything that does not run JavaScript. Google's
              // OAuth review refused this application's sign-in branding twice on it: the
              // home page "does not explain the purpose of your app", and then the app name
              // "does not match" — both true of the document actually being served.
              //
              // `crawlLinks: false` keeps it to exactly these three. Left on, the
              // prerenderer follows every link it finds and writes a signed-out snapshot of
              // the events list, the login page and the rest — pages whose content depends
              // on who is asking, frozen as whoever the build was.
              //
              // The list lives in `src/lib/serverRendered.ts`, which the root component also
              // reads to decide whether to render the outlet on the first pass. Both have to
              // agree; a page prerendered but not rendered on that pass is a blank flash,
              // and one rendered but not prerendered is a hydration mismatch.
              // Prerendering is on, but **only for the pages named below**.
              //
              // `autoStaticPathsDiscovery` is the one that matters: left at its default it
              // walks the route tree and prerenders everything it can reach, and the `pages`
              // list only sets options for the ones it names. That rendered twenty-two routes
              // — `/auth/callback`, `/super-admin/users`, `/events/` — minutes of build time
              // to produce shells identical to the one the fallback already serves.
              //
              // They were harmless: a route outside `SERVER_RENDERED_PATHS` renders no outlet
              // on its first pass, so each was the same empty shell. Harmless waste is still
              // waste, and a file named `super-admin/users/index.html` invites exactly the
              // wrong question from whoever finds it.
              //
              // `filter` is the second lock. Discovery is off, so nothing should reach it —
              // but this list is the same one the root component gates on, and the two going
              // out of step is the failure that would put a signed-out snapshot of a private
              // page on disk. Cheap to state twice.
              // And the **shell**, `_shell.html`: the document every other address boots from —
              // the general bar and an empty `<main>`, as their first client pass is.
              // steel_online serves it for any address with no page of its own; serving the
              // front page's document there made every other page disagree with it on
              // hydration (React #418) and render twice.
              // Rendered from `/events` — any real address that is not a page of its own: in the
              // shell only the root renders (`router.isShell()`), so which one does not show.
              // Not `/`, which the build renders once as the front page and then skips.
              spa: { enabled: true, maskPath: "/events", prerender: { outputPath: "/_shell.html" } },
              prerender: {
                enabled: true,
                crawlLinks: false,
                autoStaticPathsDiscovery: false,
                filter: (page: { path: string }) =>
                  page.path === "/events" ||
                  (SERVER_RENDERED_PATHS as readonly string[]).includes(
                    page.path.length > 1 ? page.path.replace(/\/$/, "") : page.path,
                  ),
              },
              pages: SERVER_RENDERED_PATHS.map((path) => ({
                path,
                prerender: { enabled: true },
              })),
            }),
      }),
      react(),
      // **React Compiler**, through Babel: it memoises components and hooks itself, so the
      // code is written without `useMemo`/`useCallback` for performance's sake. Every
      // component is expected to follow the Rules of React — oxlint's `react` rules are the
      // compiler's own checks, so a component that would be skipped fails the lint instead.
      babel({ presets: [reactCompilerPreset()] }),
      // Tailwind CSS v4. There is no tailwind.config.js: v4 is configured from CSS
      // (`@theme` in src/index.css), which is also where the shadcn/ui design tokens live.
      tailwindcss(),
      // Type-check on the fly: runs `tsc --noEmit` in a worker during dev (errors shown
      // in an overlay + terminal) and fails `vite build` on type errors.
      checker({ typescript: true }),
    ],
    build: {
      // Browsers up to four years old.
      //
      // A club's entry desk is whatever laptop somebody brought and a spectator's phone at a
      // venue is whatever they own; neither is a machine anybody keeps current. This is the
      // line — the browsers shipped from roughly the middle of 2022 — and it is what decides
      // the syntax the bundler is allowed to emit, so a phone of that vintage parses the
      // code instead of throwing on one operator nobody thought about.
      //
      // **Not `@vitejs/plugin-legacy`**, which was tried first and cannot work here. It does
      // its job by rewriting the HTML — a `nomodule` fallback beside the module script — and
      // in this project the HTML is written by TanStack Start's prerenderer, not by Vite. It
      // built ninety legacy chunks that nothing referenced and emitted no polyfill at all.
      // Dead weight wearing the shape of support is worse than no support, so it is gone and
      // this is the honest version: a real syntax floor, enforced by the bundler.
      //
      // What this does not do is polyfill a *missing method* on a browser inside the window.
      // Everything the application calls is older than the floor; the day that stops being
      // true, the fix is a polyfill import in the entry Start generates, and it will need
      // one of Start's hooks to get there.
      target: ["chrome104", "edge104", "firefox103", "safari15.6"],
      // The main chunk is about 1.7 MB minified; warned about from 2 MB, so a jump past that
      // is noticed. Splitting the big libraries out of it is the real fix, not yet done.
      chunkSizeWarningLimit: 2000,
    },

    // The version the footer shows, baked in at build time.
    //
    // Read from package.json rather than fetched from `/api/version`, for two reasons: a
    // footer on every page should not cost a request, and a venue machine with no network
    // must still be able to say what it is running. package.json is bumped in lockstep
    // with the workspace `Cargo.toml`, so this is the same number the server reports.
    define: {
      __APP_VERSION__: JSON.stringify(pkg.version),
      __STEEL_ENV__: JSON.stringify(steelEnv),
    },
    // Both SPA builds write to the **default** output and are moved afterwards by
    // `scripts/build-spa.mjs`. Pointing `outDir` at `dist-http` instead looks tidier and
    // is quietly broken: Start prerenders the shell by booting a preview server, and that
    // server is rooted at the default location — so the shell came out referencing the
    // *other* build's asset names, every module 404'd into `index.html`, and the venue
    // phone got a blank page with six MIME errors. Building where the prerender expects
    // and moving the finished directory keeps each shell with its own assets.
    // `@/*` -> `src/*`, mirroring tsconfig.json's `paths`. shadcn/ui components are
    // vendored into src/components/ui and import `@/lib/utils` through this alias.
    resolve: {
      alias: {
        "@": fileURLToPath(new URL("./src", import.meta.url)),
      },
    },
    // Tauri talks to a fixed dev server; fail loudly instead of hopping ports.
    //
    // Keep this in step with `devUrl` in steel_app/tauri.conf.json. `strictPort` is what
    // makes a mismatch obvious — vite refuses to start rather than quietly moving to the
    // next free port and leaving Tauri pointed at nothing.
    clearScreen: false,
    server: {
      port: 5174,
      strictPort: true,
      // **Every interface, not just loopback.** One codebase is served in four places and
      // two of them are *another machine's browser* — the venue surface (APP_HTTP) and a
      // helper's phone. Neither can reach a dev server bound to `[::1]`, so the screens most
      // worth testing from a second device could only ever be tested from this one.
      //
      // A development server on the LAN, deliberately. The race-day equivalent is a
      // steel_app serving the venue bundle to the same phones; see
      // `docs/FRONTEND_ENVIRONMENTS.md`.
      host: true,
      // **The dev server must not watch the build outputs.**
      //
      // Vite ignores `build.outDir` by default, which covers `dist/` — and then
      // `scripts/build-spa.mjs` finishes by *renaming* `dist/client` to `dist-http/client`,
      // a directory the default list has never heard of. So a production build landed a few
      // hundred files under a watched path and the dev server answered the only way it can:
      // a burst of full page reloads, twenty inside one second.
      //
      // The symptom is not "the dev server is noisy". It is a page that never settles long
      // enough to finish loading — every reload throws away the requests in flight and
      // starts them again — while the server it is talking to is perfectly healthy, which
      // is what makes it so hard to place from the outside.
      watch: {
        ignored: ["**/dist/**", "**/dist-http/**", "**/dist-cloud/**", "**/.output/**"],
      },
      // HTTPS when `STEEL_DEV_CERT`/`STEEL_DEV_KEY` name a certificate. The browser only
      // talks to a serial station from a *secure context*, and a dev server on a LAN
      // address over plain HTTP is not one — so testing the station screen from another
      // machine needs this. `scripts/dev-stack.sh --https` makes the pair.
      ...(process.env.STEEL_DEV_CERT && process.env.STEEL_DEV_KEY
        ? {
            https: {
              cert: readFileSync(process.env.STEEL_DEV_CERT),
              key: readFileSync(process.env.STEEL_DEV_KEY),
            },
          }
        : {}),
      // Vite rejects requests whose Host header it does not recognise, so a reverse
      // proxy fronting the dev server needs its hostname listed here.
      allowedHosts: ["steel.meshons.hu", "steel.meshons.dev"],
      // The frontend calls the API on its own origin, so the dev server has to route
      // `/api` to steel_online the way a reverse proxy would in front of a deployment.
      proxy: {
        "/api": {
          target: process.env.STEEL_API_TARGET ?? "http://127.0.0.1:8080",
          changeOrigin: true,
        },
        // The few pages steel_online answers itself rather than the frontend: a race's and an
        // organisation's preview picture, and the search engines' two files (`seo.rs`).
        // The Host is passed through unchanged: each of them prints or links the site's own
        // address, which `seo.rs` reads from it — rewritten, a preview said `127.0.0.1:8080`.
        "^/(events|organisations|users)/[^/]+/preview\\.png|^/(sitemap\\.xml|robots\\.txt)$": {
          target: process.env.STEEL_API_TARGET ?? "http://127.0.0.1:8080",
          changeOrigin: false,
        },
      },
    },
  };
});
