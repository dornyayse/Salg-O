import { FormattedMessage } from "react-intl";

import { authErrorId } from "@/auth/useAuth";

/**
 * Renders a Firebase auth failure as a translated sentence.
 *
 * Each case is a literal `FormattedMessage` rather than a lookup table because the
 * formatjs Vite transform derives message ids from the `defaultMessage` literal it can
 * see at build time.
 */
export function AuthError({ error }: { error: unknown }) {
  const id = authErrorId(error);
  // An error nothing above recognises keeps its own words beside the sentence. The Google
  // flow's failures are written for a person ("the deployment could not complete the
  // sign-in: …"), and "something went wrong" alone left nobody able to say what.
  const detail = id === "unknown" ? detailOf(error) : null;

  return (
    <p role="alert" className="text-sm text-destructive">
      {renderMessage(id)}
      {detail ? <span className="mt-1 block break-words text-xs opacity-80">{detail}</span> : null}
    </p>
  );
}

function detailOf(error: unknown): string | null {
  if (error instanceof Error && error.message) return error.message;
  if (typeof error === "string" && error) return error;
  return null;
}

function renderMessage(id: string) {
  switch (id) {
    case "invalidEmail":
      return (
        <FormattedMessage
          defaultMessage="That email address is not valid."
          description="Auth error: malformed email"
        />
      );
    case "weakPassword":
      return (
        <FormattedMessage
          defaultMessage="Passwords must be at least 6 characters."
          description="Auth error: password too short or missing"
        />
      );
    case "emailInUse":
      return (
        <FormattedMessage
          defaultMessage="An account already exists for that email. Try signing in instead."
          description="Auth error: email already registered"
        />
      );
    case "invalidCredentials":
      return (
        <FormattedMessage
          defaultMessage="Wrong email or password."
          description="Auth error: credentials rejected"
        />
      );
    case "tooManyRequests":
      return (
        <FormattedMessage
          defaultMessage="Too many attempts. Wait a moment and try again."
          description="Auth error: rate limited by Firebase"
        />
      );
    case "otherWayIn":
      return (
        <FormattedMessage
          defaultMessage="This email already has an account, made another way — sign in the way you did before (Google, Apple or email)."
          description="Auth error: the same email is registered through another sign-in method"
        />
      );
    case "popupClosed":
      return (
        <FormattedMessage
          defaultMessage="The Google sign-in window closed before finishing."
          description="Auth error: OAuth popup dismissed"
        />
      );
    case "unauthorizedDomain":
      return (
        <FormattedMessage
          defaultMessage="This site's address is not authorised in Firebase. Add it under Authentication → Settings → Authorized domains."
          description="Auth error: origin missing from Firebase authorized domains"
        />
      );
    case "providerDisabled":
      return (
        <FormattedMessage
          defaultMessage="That sign-in method is turned off in Firebase. Enable it under Authentication → Sign-in method."
          description="Auth error: provider not enabled in the Firebase console"
        />
      );
    case "linkExpired":
      return (
        <FormattedMessage
          defaultMessage="That sign-in link has expired or was already used. Request a new one."
          description="Auth error: email sign-in link no longer valid"
        />
      );
    case "networkError":
      return (
        <FormattedMessage
          defaultMessage="Could not reach the authentication service. Check your connection."
          description="Auth error: network failure"
        />
      );
    case "googleNeedsABrowser":
      return (
        <FormattedMessage
          defaultMessage="Google will not sign anybody in from inside an app on a phone. Use your email address below, or sign in with the event's passphrase."
          description="Auth error: Google sign-in cannot work in the Android app"
        />
      );
    case "googleNeedsAName":
      return (
        <FormattedMessage
          defaultMessage="This page is on a network address rather than a name, and Google will not sign anybody in from one. Use your email address below, or the passphrase for the event where there is one."
          description="Auth error: Google sign-in refused because the page is on a LAN address"
        />
      );
    case "googleStarting":
      return (
        <FormattedMessage
          defaultMessage="The application is still starting. Try again in a moment."
          description="Auth error: the desktop window has not moved to its own server yet"
        />
      );
    default:
      return (
        <FormattedMessage
          defaultMessage="Something went wrong. Please try again."
          description="Auth error: unrecognised failure"
        />
      );
  }
}
