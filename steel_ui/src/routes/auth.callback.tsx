import { createFileRoute } from "@tanstack/react-router";
import { useEffect, useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { handOverToTheApp } from "@/auth/googleLoopback";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { usePageTitle } from "@/lib/windowTitle";

/**
 * Where Google sends the browser back after somebody has signed in.
 *
 * # This page runs in the browser, not in the app
 *
 * That is the whole reason it exists. The app opened the system browser at Google; Google
 * redirected here; and *here* is `http://localhost:1421/auth/callback`, which is the app's own
 * HTTP server — so the page is steel's, but the window is the browser's. It shares no storage,
 * no session and no Firebase instance with the app.
 *
 * So it cannot sign anybody in. What it can do is hand the authorization code to the machine
 * over loopback (`google_handoff.rs`) and tell the person they are done. The app's own window
 * is polling for it and finishes the job.
 *
 * It is also the one route drawn without the application's shell — see `wantsTheShell` in
 * `__root.tsx`. A nav bar here would offer somebody sitting in a browser tab the run of an
 * application they are not in: links that load a second copy of steel outside the one they
 * were signing in to, and an account menu for a session this window has not got.
 *
 * # Why the code is captured before React sees it
 *
 * The authorization code arrives in the query string and has to leave it again quickly: it is
 * worth an identity for the minute or so it lives, and a shared laptop keeps a scrolled-back
 * tab. So [`REDIRECT`] reads it at module evaluation and clears the address bar at once.
 *
 * That ordering is not only tidiness — it is a bug that happened. Reading it inside the effect
 * meant that when the component mounted a second time, which hydration and a router remount
 * both do, the effect re-read a URL its own first run had already emptied, found no code, and
 * replaced "signed in" with "that did not finish". The sign-in had worked; only the page lied
 * about it, which is the worst of both. Module scope evaluates once per page load, so a
 * remount reuses what was captured rather than re-reading nothing.
 */
export const Route = createFileRoute("/auth/callback")({
  head: () => ({ meta: [{ title: "Signing in · steel" }] }),
  component: GoogleCallback,
});

/**
 * What Google put in the URL, read once and taken straight out of the address bar.
 *
 * From `window.location` rather than the router's search params: these are Google's
 * parameters, not part of any route this application declares, and one of them is an error
 * rather than a code.
 */
const REDIRECT = captureRedirect();

function captureRedirect(): { code: string | null; state: string | null; error: string | null } {
  if (typeof window === "undefined") return { code: null, state: null, error: null };
  const params = new URLSearchParams(window.location.search);
  const captured = {
    code: params.get("code"),
    state: params.get("state"),
    error: params.get("error"),
  };
  // Only when there was something to clear, so opening this address by hand does not rewrite
  // the history entry of somebody who typed it.
  if (captured.code || captured.error) {
    history.replaceState(null, "", window.location.pathname);
  }
  return captured;
}

/**
 * Closing itself, when it is allowed to.
 *
 * `window.close()` works only on a window a script opened. A tab the browser opened from
 * Google's redirect was not one, so every browser refuses — there is no way round that and it
 * is not worth trying. It is attempted anyway because the fallback flow *does* open a window
 * by script, and there this page closes on its own and nobody ever sees it.
 *
 * A short delay first: a window that vanishes the instant it appears reads as a crash rather
 * than as success. Where it cannot close, the page underneath says what to do.
 */
function closeIfAllowed() {
  setTimeout(() => {
    try {
      window.close();
    } catch {
      // Refused, which is the ordinary case in a real browser tab.
    }
  }, 800);
}

type State =
  | { kind: "working" }
  | { kind: "done" }
  /** Somebody pressed cancel at Google. Not a fault, and must not read like one. */
  | { kind: "cancelled" }
  /** Nobody was signing in — this address was opened by hand. Also not a fault. */
  | { kind: "nothing" }
  | { kind: "failed"; because: string };

/** What the captured redirect means, before anything is attempted. */
function initialState(): State {
  if (REDIRECT.error) {
    return REDIRECT.error === "access_denied"
      ? { kind: "cancelled" }
      : { kind: "failed", because: REDIRECT.error };
  }
  if (!REDIRECT.code || !REDIRECT.state) return { kind: "nothing" };
  return { kind: "working" };
}

function GoogleCallback() {
  const intl = useIntl();
  usePageTitle([
    intl.formatMessage({
      defaultMessage: "Signing in",
      description: "Browser tab title while a Google sign-in completes",
    }),
  ]);
  // Decided from what was captured, so the first paint is already right and a remount cannot
  // arrive at a different answer.
  const [state, setState] = useState<State>(initialState);

  useEffect(() => {
    if (!REDIRECT.code || !REDIRECT.state) return;
    let stillHere = true;
    handOverToTheApp(REDIRECT.state, REDIRECT.code)
      .then(() => {
        if (stillHere) setState({ kind: "done" });
        closeIfAllowed();
      })
      .catch((error: unknown) => {
        if (stillHere) {
          setState({ kind: "failed", because: error instanceof Error ? error.message : "unknown" });
        }
      });
    return () => {
      stillHere = false;
    };
  }, []);

  return (
    <div className="grid min-h-svh place-items-center p-6">
      <div className="w-full max-w-sm">
        <Card>
          <CardHeader>
            <CardTitle>{title(state)}</CardTitle>
            <CardDescription>{description(state)}</CardDescription>
          </CardHeader>
          {state.kind === "failed" ? (
            <CardContent className="text-sm text-muted-foreground">{state.because}</CardContent>
          ) : null}
        </Card>
      </div>
    </div>
  );
}

function title(state: State) {
  switch (state.kind) {
    case "done":
      return (
        <FormattedMessage
          defaultMessage="Signed in — you can close this tab"
          description="Heading after the browser has handed the sign-in back to the app"
        />
      );
    case "cancelled":
      return (
        <FormattedMessage
          defaultMessage="Sign-in cancelled"
          description="Heading when somebody pressed cancel at Google"
        />
      );
    case "nothing":
      return (
        <FormattedMessage
          defaultMessage="Nothing to finish here"
          description="Heading when this page was opened directly rather than by a sign-in"
        />
      );
    case "failed":
      return (
        <FormattedMessage
          defaultMessage="That did not finish"
          description="Heading when the browser could not hand the sign-in back"
        />
      );
    case "working":
      return (
        <FormattedMessage
          defaultMessage="Finishing…"
          description="Heading while the browser hands the sign-in back to the app"
        />
      );
  }
}

function description(state: State) {
  switch (state.kind) {
    case "done":
      return (
        <FormattedMessage
          defaultMessage="Go back to <app>Salg-O</app>. It has your sign-in already."
          description="What to do once the browser is finished"
        />
      );
    case "cancelled":
      return (
        <FormattedMessage
          defaultMessage="Nothing has changed. Try again in <app>Salg-O</app> if you meant to."
          description="Shown when somebody cancelled at Google"
        />
      );
    case "nothing":
      return (
        <FormattedMessage
          defaultMessage="This is where a Google sign-in comes back to. Start one in <app>Salg-O</app> and it will bring you here."
          description="Shown when this page was opened directly"
        />
      );
    case "failed":
      return (
        <FormattedMessage
          defaultMessage="Start again in <app>Salg-O</app>. This page cannot be retried — a sign-in only travels once."
          description="What to do when the handoff failed"
        />
      );
    case "working":
      return (
        <FormattedMessage
          defaultMessage="Handing your sign-in back to the app on this machine."
          description="Shown while the code is posted to the machine"
        />
      );
  }
}
