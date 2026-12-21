import { createFileRoute } from "@tanstack/react-router";
import { getApps, initializeApp } from "firebase/app";
import {
  type Auth,
  browserPopupRedirectResolver,
  GoogleAuthProvider,
  inMemoryPersistence,
  initializeAuth,
  signInWithPopup,
  signOut,
} from "firebase/auth";
import { useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { isDesktopReturn } from "@/auth/googleDesktop";
import { appleProvider } from "@/auth/apple";
import { AppleButton } from "@/components/AppleButton";
import { GoogleButton } from "@/components/GoogleButton";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { firebaseConfig } from "@/firebase";
import { usePageTitle } from "@/lib/windowTitle";
import { APP_NAME as SHOWN_NAME } from "@/lib/brand";

/**
 * The deployment's page that signs the **desktop app** in with Google — step 2 of
 * `auth/googleDesktop.ts`. Opened by the app in the default browser; nothing links to it.
 *
 * On the deployment's domain, so Google's ordinary popup works here as it does on the sign-in
 * page — but **not through it**: a Firebase instance of its own, kept in memory and signed out
 * again, so whoever is signed in to steel in this browser stays exactly as they were. What
 * leaves is Google's ID token, in the fragment of a redirect to the app's own callback on this
 * machine, which is the only address it is sent to (`isDesktopReturn`).
 *
 * Drawn without the application's shell, for `/auth/callback`'s reason.
 */
export const Route = createFileRoute("/desktop-sign-in")({
  head: () => ({ meta: [{ title: `Sign in to the ${SHOWN_NAME} app` }] }),
  component: DesktopSignIn,
});

const APP_NAME = "desktop-sign-in";
let isolated: Auth | null = null;

/** Firebase for this page only: a second app instance, held in memory. */
function isolatedAuth(): Auth {
  if (isolated) return isolated;
  const app = getApps().find((a) => a.name === APP_NAME) ?? initializeApp(firebaseConfig, APP_NAME);
  isolated = initializeAuth(app, {
    persistence: inMemoryPersistence,
    popupRedirectResolver: browserPopupRedirectResolver,
  });
  return isolated;
}

function readRequest(): { state: string; back: string; provider: "google" | "apple" } | null {
  if (typeof window === "undefined") return null;
  const params = new URLSearchParams(window.location.search);
  const state = params.get("state");
  const back = params.get("return");
  if (!state || !back || !/^[0-9a-f]{16,64}$/.test(state) || !isDesktopReturn(back)) return null;
  return { state, back, provider: params.get("provider") === "apple" ? "apple" : "google" };
}

/**
 * Apple: signed in here, then a session minted for that person to carry back
 * (`steel_event::handoff_token`) — Apple's own token cannot be replayed in the app.
 */
async function appleSession(auth: Auth): Promise<string> {
  const result = await signInWithPopup(auth, appleProvider());
  const idToken = await result.user.getIdToken();
  const res = await fetch("/api/auth/handoff-token", { method: "POST", headers: { Authorization: `Bearer ${idToken}` } });
  if (!res.ok) throw new Error((await res.text()) || `the deployment answered ${res.status}`);
  const { custom_token } = (await res.json()) as { custom_token?: string };
  if (!custom_token) throw new Error("The deployment returned no session.");
  return custom_token;
}

function DesktopSignIn() {
  const intl = useIntl();
  usePageTitle([
    intl.formatMessage({ defaultMessage: "Sign in to the Salg-O app", description: "Title of the deployment's page that signs the desktop app in" }),
  ]);
  const [request] = useState(readRequest);
  const [phase, setPhase] = useState<"ready" | "working" | "sent" | { failed: string }>("ready");

  const go = async () => {
    if (!request) return;
    setPhase("working");
    try {
      const auth = isolatedAuth();
      let fragment: URLSearchParams;
      if (request.provider === "apple") {
        const customToken = await appleSession(auth).finally(() => signOut(auth));
        fragment = new URLSearchParams({ state: request.state, custom_token: customToken });
      } else {
        const provider = new GoogleAuthProvider();
        provider.setCustomParameters({ prompt: "select_account" });
        const result = await signInWithPopup(auth, provider);
        const idToken = GoogleAuthProvider.credentialFromResult(result)?.idToken;
        await signOut(auth);
        if (!idToken) throw new Error("Google returned no token.");
        fragment = new URLSearchParams({ state: request.state, id_token: idToken });
      }
      setPhase("sent");
      window.location.replace(`${request.back}#${fragment}`);
    } catch (error) {
      const code = (error as { code?: string }).code;
      if (code === "auth/popup-closed-by-user" || code === "auth/cancelled-popup-request") {
        setPhase("ready");
        return;
      }
      setPhase({ failed: error instanceof Error ? error.message : String(error) });
    }
  };

  return (
    <div className="grid min-h-svh place-items-center p-6">
      <div className="w-full max-w-sm">
        <Card>
          <CardHeader>
            <CardTitle>
              <FormattedMessage defaultMessage="Sign in to the <app>Salg-O</app> app" description="Title of the deployment's page that signs the desktop app in" />
            </CardTitle>
            <CardDescription>
              {request ? (
                <FormattedMessage
                  defaultMessage="The <app>Salg-O</app> app on this device asked to sign in. Continue, and the app gets the sign-in."
                  description="Under the title of the desktop app's sign-in page"
                />
              ) : (
                <FormattedMessage
                  defaultMessage="This page is opened by the <app>Salg-O</app> app on this computer when it signs in. Start the sign-in from the app."
                  description="When the desktop sign-in page was opened without the app's request"
                />
              )}
            </CardDescription>
          </CardHeader>
          {request ? (
            <CardContent className="grid gap-3">
              {phase === "sent" ? (
                <p className="text-sm text-muted-foreground">
                  <FormattedMessage
                    defaultMessage="Handing your sign-in back to the app on this machine."
                    description="Shown while the code is posted to the machine"
                  />
                </p>
              ) : (
                request.provider === "apple" ? (
                  <AppleButton onClick={() => void go()} disabled={phase === "working"}>
                    <FormattedMessage defaultMessage="Continue with Apple" description="Apple sign-in button label" />
                  </AppleButton>
                ) : (
                  <GoogleButton onClick={() => void go()} disabled={phase === "working"}>
                    <FormattedMessage defaultMessage="Continue with Google" description="Google sign-in button on the desktop app's sign-in page" />
                  </GoogleButton>
                )
              )}
              {typeof phase === "object" ? <p className="text-sm text-destructive">{phase.failed}</p> : null}
            </CardContent>
          ) : null}
        </Card>
      </div>
    </div>
  );
}
