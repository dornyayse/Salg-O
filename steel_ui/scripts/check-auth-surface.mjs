#!/usr/bin/env node
/**
 * The four places this frontend runs in, and what signing in means in each.
 *
 * Run with `npm run check:auth-surface`. Same shape as the other check scripts and no test
 * framework on purpose: `auth/surface.ts` is deliberately a pure reading of `window` and
 * `navigator`, so every case here is set up by saying what those are.
 *
 * This exists because the bug it pins was not a bug in a flow — every flow worked where it
 * was written — but in deciding which one applies. One boolean ("are we in a webview?")
 * answered for four situations, and the desktop app ended up on a branch that could not
 * work from the address it had moved itself to, silently. A table nobody can quietly
 * collapse back into a boolean is the guard.
 */
import { googleFlow, surfaceKind, hasVenueSignIn } from "../src/auth/surface.ts";
import { somewhereHere, AFTER_SIGN_IN } from "../src/auth/afterSignIn.ts";

let failures = 0;
const check = (what, got, want) => {
  const g = JSON.stringify(got);
  const w = JSON.stringify(want);
  if (g !== w) {
    failures += 1;
    console.log(`FAIL ${what}\n  got:  ${g}\n  want: ${w}`);
  } else {
    console.log(`OK   ${what}`);
  }
};

/** Puts the page somewhere: an address, a webview or not, an app's marker or not. */
function place({ href, tauri = false, android = false, servedByApp = false }) {
  const url = new URL(href);
  globalThis.window = {
    location: { protocol: url.protocol, hostname: url.hostname, origin: url.origin },
  };
  if (tauri) globalThis.window.__TAURI_INTERNALS__ = {};
  if (servedByApp) globalThis.window.__STEEL_APP__ = { origin: url.origin, lan: "" };
  // Node supplies its own `navigator` and will not let it be assigned over, so it is
  // replaced by definition rather than by assignment.
  Object.defineProperty(globalThis, "navigator", {
    configurable: true,
    value: {
      userAgent: android
        ? "Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36"
        : "Mozilla/5.0 (X11)",
    },
  });
}

// 1. The cloud: an ordinary browser on the deployment's domain.
place({ href: "https://steel.example.org/login" });
check("cloud is the cloud", surfaceKind(), "cloud");
check("cloud signs in with a popup", googleFlow(), { kind: "popup" });
check("cloud has no event passphrase", hasVenueSignIn(), false);

// 2. The desktop app, once it has moved onto the server it is running. The marker is
//    present here too — it really is a page served by a steel_app — so the webview, not the
//    address, is what has to tell this apart from case 3.
place({ href: "http://localhost:1421/login", tauri: true, servedByApp: true });
check("the desktop window is the desktop", surfaceKind(), "desktop");
check("the desktop window signs in through the deployment's page for it", googleFlow(), {
  kind: "desktop-page",
});
check("the desktop window can use a passphrase", hasVenueSignIn(), true);

// 3. The same address, in a real browser on the same machine. An ordinary popup: no
//    fallback window to open, and `localhost` is authorised by Firebase out of the box.
place({ href: "http://localhost:1421/login", servedByApp: true });
check("a browser on the machine is a venue browser", surfaceKind(), "venue");
check("a browser on localhost signs in with a popup", googleFlow(), { kind: "popup" });

// 4. A helper's phone, pointed at that machine across the venue's network. The address is
//    not one Firebase will ever accept, and that is knowable before anybody presses a
//    button — which is the whole point of saying so here.
place({ href: "http://192.168.1.9:1421/login", servedByApp: true });
check("a phone on the network is a venue browser", surfaceKind(), "venue");
check("a LAN address cannot use Google", googleFlow(), {
  kind: "unavailable",
  because: "origin",
});

// 5. The phone app. It has one window and Google refuses an Android webview whatever the
//    address — so for a long time there was nothing to offer here at all. Now it gets the
//    platform's own account picker (Credential Manager, a bottom sheet, one tap), with the
//    system browser behind it for a device that cannot use one: no Play Services, or a signing
//    key Google has not been told about. Both end in the same `signInWithCredential`.
place({ href: "http://localhost:1421/login", tauri: true, servedByApp: true, android: true });
check("the phone app is android", surfaceKind(), "android");
check("the phone app signs in with the platform picker", googleFlow(), {
  kind: "native-then-browser",
});

// 6. The desktop window in the second before it has moved. Not a failure — it ends by
//    itself — so it is reported as its own state rather than as "not available".
place({ href: "http://tauri.localhost/login", tauri: true });
check("the desktop window before it moves is still the desktop", surfaceKind(), "desktop");
check("the desktop window before it moves is starting", googleFlow(), {
  kind: "unavailable",
  because: "starting",
});

// 7. A deployment reached by its name over plain HTTP, and one behind a proxy on a
//    non-standard port. Both are names somebody could authorise, so neither is refused here.
place({ href: "http://steel.example.org:8080/login" });
check("a named host on a port is still the cloud", googleFlow(), { kind: "popup" });

// 8. The cloud surface on an address rather than a name: a development server bound to the
//    LAN, or a deployment reached by IP. Still the cloud, and still offered the popup — the
//    shape of a hostname does not decide what a project has authorised, and a deployment may
//    authorise a fixed address. See the note on the `cloud` branch of `googleFlow`.
place({ href: "http://192.168.1.113:5174/login" });
check("a bare address is still the cloud", surfaceKind(), "cloud");
check("a cloud page on an address keeps its popup", googleFlow(), { kind: "popup" });

// Where somebody lands after signing in, which is taken off the address and therefore is
// an open redirect if it is believed. The sign-in page is the worst place in the
// application to have one: the destination is reached straight after a password is typed,
// from our own domain, and is therefore trusted.
check("a path inside the app is kept", somewhereHere("/pair?code=H7K2QXAB"), "/pair?code=H7K2QXAB");
check("nothing given goes to the default", somewhereHere(undefined), AFTER_SIGN_IN);
check("an absolute URL is refused", somewhereHere("https://not-us.example/"), AFTER_SIGN_IN);
// The one a `startsWith("/")` check lets through: a URL with the scheme left off.
check("a scheme-relative URL is refused", somewhereHere("//not-us.example/"), AFTER_SIGN_IN);
check("a backslash pair is refused", somewhereHere("/\\not-us.example/"), AFTER_SIGN_IN);
check("a scheme after the slash is refused", somewhereHere("/javascript:alert(1)"), AFTER_SIGN_IN);
// Browsers strip these before parsing, so the check above would have looked at a different
// string from the one that is resolved.
check("a tab inside it is refused", somewhereHere("/\thttps://not-us.example"), AFTER_SIGN_IN);
check("a newline inside it is refused", somewhereHere("/\n//not-us.example"), AFTER_SIGN_IN);

console.log(failures === 0 ? "\nall surfaces agree" : `\n${failures} disagreed`);
process.exit(failures === 0 ? 0 : 1);
