import { createFileRoute } from "@tanstack/react-router";
import { useEffect, useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { handOverToTheDesktop } from "@/auth/googleDesktop";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { usePageTitle } from "@/lib/windowTitle";

/**
 * Where the deployment's `/desktop-sign-in` sends the browser back to — step 3 of
 * `auth/googleDesktop.ts`. `/auth/callback`'s twin for the desktop's own route: in the browser,
 * on this machine's server, posting what arrived to the machine for the app's window to
 * collect. Google's ID token comes in the **fragment**, which no server ever sees, and is taken
 * out of the address bar before React renders.
 */
export const Route = createFileRoute("/auth/desktop-callback")({
  head: () => ({ meta: [{ title: "Signing in · steel" }] }),
  component: DesktopCallback,
});

const ARRIVED = captureFragment();

function captureFragment(): { state: string | null; idToken: string | null; customToken: string | null } {
  if (typeof window === "undefined") return { state: null, idToken: null, customToken: null };
  const params = new URLSearchParams(window.location.hash.slice(1));
  // Google's ID token, or — Apple — a session the deployment minted (`handoff_token`).
  const captured = { state: params.get("state"), idToken: params.get("id_token"), customToken: params.get("custom_token") };
  if (captured.idToken || captured.customToken) history.replaceState(null, "", window.location.pathname);
  return captured;
}
const CARRIED = Boolean(ARRIVED.idToken || ARRIVED.customToken);

type State =
  | { kind: "working" }
  | { kind: "done" }
  | { kind: "cancelled" }
  | { kind: "nothing" }
  | { kind: "failed"; because: string };

function DesktopCallback() {
  const intl = useIntl();
  usePageTitle([
    intl.formatMessage({
      defaultMessage: "Signing in",
      description: "Browser tab title while a Google sign-in completes",
    }),
  ]);
  const [state, setState] = useState<State>(() =>
    ARRIVED.state && CARRIED ? { kind: "working" } : { kind: "nothing" },
  );

  useEffect(() => {
    if (!ARRIVED.state || !CARRIED) return;
    let stillHere = true;
    handOverToTheDesktop(ARRIVED.state, { idToken: ARRIVED.idToken ?? undefined, customToken: ARRIVED.customToken ?? undefined })
      .then(() => stillHere && setState({ kind: "done" }))
      .catch((error: unknown) => {
        if (stillHere) setState({ kind: "failed", because: error instanceof Error ? error.message : "unknown" });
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
