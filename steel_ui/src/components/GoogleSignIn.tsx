import { useHydrated } from "@/lib/useHydrated";
import { Link } from "@tanstack/react-router";
import { type ReactNode, useState } from "react";
import { FormattedMessage } from "react-intl";

import { type GoogleFlow, googleFlow, hasVenueSignIn } from "@/auth/surface";
import { appleFlow } from "@/auth/apple";
import { AppleButton } from "@/components/AppleButton";
import { GoogleButton } from "@/components/GoogleButton";
import { PairThisDevice } from "@/components/PairThisDevice";

/**
 * The Google button, or the reason there isn't one.
 *
 * Two of the four surfaces cannot sign anybody in with Google — the phone app, and a
 * browser on a venue machine's network address — and on both of them the failure is a
 * property of where the page is, known before anybody touches it. So it is said before,
 * next to what to do instead, rather than after a press that was never going to work.
 *
 * Decided in an effect rather than during the render: the answer depends on `window`, which
 * the server render does not have, and a first client render that disagreed with it would
 * be a hydration mismatch. Until it runs, the button is shown — that is the right answer
 * for the cloud, which is where nearly every first paint happens.
 */
export function GoogleSignIn({
  onClick,
  onApple,
  disabled,
  children,
}: {
  onClick: () => void;
  /** Sign in with Apple, offered under Google wherever Apple can go (`auth/apple.ts`). */
  onApple?: () => void;
  disabled?: boolean;
  children: ReactNode;
}) {
  // Asked of the live page, never of the prerendered one, which a popup must match.
  const hydrated = useHydrated();
  const flow: GoogleFlow = hydrated ? googleFlow() : { kind: "popup" };
  const venue = hydrated && hasVenueSignIn();
  const [showOther, setShowOther] = useState(false);

  if (flow.kind === "unavailable" && flow.because !== "starting") {
    return (
      <div className="grid gap-3">
        {/* Offered first, because it is the one that ends with this device signed in as
            the person themselves — the sentence below is the explanation, not the way out. */}
        <PairThisDevice />
        <div className="rounded-md border border-dashed p-4 text-sm text-muted-foreground">
          {flow.because === "webview" ? (
            <FormattedMessage
              defaultMessage="Google sign-in is not available in the app on a phone — Google refuses it there, whatever the address. Sign in with your email below."
              description="Why the Google button is missing in the Android app"
            />
          ) : (
            <FormattedMessage
              defaultMessage="Google sign-in is not available on this machine's network address. Sign in with your email below, or with the event's passphrase."
              description="Why the Google button is missing on a venue machine's LAN address"
            />
          )}
          {venue ? (
            <>
              {" "}
              <Link
                to="/venue"
                className="font-medium text-foreground underline"
              >
                <FormattedMessage
                  defaultMessage="Sign in for an event"
                  description="Link to the event passphrase sign-in"
                />
              </Link>
            </>
          ) : null}
        </div>
      </div>
    );
  }

  return (
    <div className="grid gap-2">
      <GoogleButton
        onClick={onClick}
        disabled={disabled || flow.kind === "unavailable"}
      >
        {children}
      </GoogleButton>
      {onApple && (!hydrated || appleFlow().kind !== "unavailable") ? (
        <AppleButton onClick={onApple} disabled={disabled || flow.kind === "unavailable"}>
          <FormattedMessage defaultMessage="Continue with Apple" description="Apple sign-in button label" />
        </AppleButton>
      ) : null}

      {/* Both app surfaces get the same way out, kept out of the way.
          Google there needs the system browser to open and the deployment to be configured
          for it — two things that are true of a current app against a current deployment, and
          not necessarily of an older one somebody has not updated. That failure ends with a
          person who cannot sign in and no second option, which is the state this avoids. It
          is offered rather than shown: the ordinary path is one press above. */}
      {flow.kind === "system-browser" || flow.kind === "desktop-page" ? (
        showOther ? (
          <PairThisDevice />
        ) : (
          <button
            type="button"
            className="text-xs text-muted-foreground underline-offset-4 hover:underline"
            onClick={() => setShowOther(true)}
          >
            <FormattedMessage
              defaultMessage="Google not working? Sign in using another device"
              description="Reveals pairing as a fallback in the desktop app"
            />
          </button>
        )
      ) : null}
    </div>
  );
}
