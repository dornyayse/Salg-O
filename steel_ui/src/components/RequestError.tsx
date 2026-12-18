import { type IntlShape, useIntl } from "react-intl";

import { surfaceKind } from "@/auth/surface";

/**
 * What a failed API request should say, as a string.
 *
 * Separate from the component below because the same sentence is wanted in two shapes. A
 * form has somewhere to put a line of red text under it; the events list has not — the row
 * is the whole of the interface and the only place left to say anything is a snackbar,
 * which takes a string. Working the message out twice is how the two come to disagree,
 * and the disagreement would be invisible: both look right on their own screen.
 *
 * A 404 from the event and organisation routes means "not yours" as well as "gone" — the
 * server deliberately does not distinguish them, so that a stranger cannot probe for what
 * exists — and the message covers both rather than claiming it is missing.
 *
 * Returns `null` for no error at all, which is not the same as an error with nothing to
 * say: a form that has never been submitted must not greet anybody with "that did not
 * work".
 */
/**
 * The field a refused document was refused at, when the server named one (`X-Steel-Field`,
 * from a format's `validate`) — for a form to put the sentence beside that box.
 */
export function refusedField(error: unknown): string | null {
  if (typeof error !== "object" || error === null || !("response" in error)) return null;
  const headers = (error as { response?: { status?: number; headers?: Record<string, unknown> } }).response;
  if (headers?.status !== 400) return null;
  const field = headers.headers?.["x-steel-field"];
  return typeof field === "string" && field ? field : null;
}

export function requestErrorText(error: unknown, intl: IntlShape): string | null {
  if (!error) return null;

  const response =
    typeof error === "object" && error !== null && "response" in error
      ? (error as { response?: { status?: number; data?: unknown } }).response
      : undefined;
  const status = response?.status;

  // The server sends a plain-text reason for 400s (e.g. "cannot demote the last
  // owner"), which is more useful than anything generic we could substitute. A 409
  // carries JSON instead — the client is meant to act on it — but its `error` field is
  // the same kind of sentence, and "this event is already on this machine" beats "that
  // did not work" by the whole of its content.
  const conflict =
    status === 409 &&
    typeof response?.data === "object" &&
    response.data !== null &&
    typeof (response.data as { error?: unknown }).error === "string"
      ? (response.data as { error: string }).error
      : undefined;
  const detail =
    (status === 400 && typeof response?.data === "string" ? response.data : undefined) ?? conflict;
  if (detail) return detail;

  if (status === 404) {
    return intl.formatMessage({
      defaultMessage: "That is unavailable, or you no longer have a role on it.",
      description: "Error when a request returns 404",
    });
  }
  if (status === 401 && surfaceKind() === "venue") {
    // An account cannot be renewed on a venue's network with no internet; the phrase can.
    return intl.formatMessage({
      defaultMessage: "Your session has ended, and an account cannot be renewed here without internet. Sign in with the race's phrase instead.",
      description: "Error when a request is unauthenticated, in a browser on a venue machine",
    });
  }
  if (status === 401) {
    return intl.formatMessage({
      defaultMessage: "Your session expired. Sign in again.",
      description: "Error when a request is unauthenticated",
    });
  }
  return intl.formatMessage({
    defaultMessage: "That did not work. Please try again.",
    description: "Generic error for a failed request",
  });
}

/** Renders a failed API request. See [`requestErrorText`] for what it says and why. */
export function RequestError({ error }: { error: unknown }) {
  const intl = useIntl();
  const text = requestErrorText(error, intl);
  if (!text) return null;

  return (
    <p role="alert" className="text-sm text-destructive">
      {text}
    </p>
  );
}
