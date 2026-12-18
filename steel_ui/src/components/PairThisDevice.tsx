import { useMutation } from "@tanstack/react-query";
import { useEffect, useRef, useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import {
  cloudBase,
  type Pairing,
  readable,
  startPairing,
  waitForPairing,
} from "@/api/pairing";
import { surfaceKind } from "@/auth/surface";
import { Button } from "@/components/ui/button";
import { openExternally } from "@/lib/openExternally";

/**
 * Signing this device in from somewhere that can.
 *
 * Shown where Google is refused — the phone app, and a browser on a venue machine's network
 * address. The device asks for a code, shows it, and waits; somebody signs in on an ordinary
 * browser and types the code there; the session arrives here.
 *
 * The waiting is deliberately not a spinner with nothing else on screen: the person holding
 * this device has to go and do something on another one, and the screen they left has to
 * still say what that was when they come back.
 */
export function PairThisDevice() {
  const intl = useIntl();
  const [pairing, setPairing] = useState<Pairing | null>(null);
  const [outcome, setOutcome] = useState<"expired" | null>(null);
  const abort = useRef<AbortController | null>(null);

  // Stopped when the screen goes away, so a pairing nobody is watching is not still being
  // asked about from a background tab for the rest of its ten minutes.
  useEffect(() => () => abort.current?.abort(), []);

  const begin = useMutation({
    mutationFn: async () => {
      setOutcome(null);
      const started = await startPairing({
        kind: surfaceKind(),
        name: deviceName(),
      });
      setPairing(started);
      abort.current?.abort();
      abort.current = new AbortController();
      const result = await waitForPairing(started, { signal: abort.current.signal });
      if (result === "expired") {
        setPairing(null);
        setOutcome("expired");
      }
      // "signed-in" needs nothing done here: `onAuthStateChanged` fires and whatever is
      // showing this is already watching that.
    },
  });

  // Asked for rather than assumed: on both surfaces that see this screen, the address the
  // page came from is not the address somebody has to go to.
  const [where, setWhere] = useState(`${hereFallback()}/pair`);
  // The same place, as something that can actually be opened. Kept separately because one
  // is for reading out loud and the other is for pressing, and stripping the scheme off an
  // address makes it unusable as a link.
  const [approveAt, setApproveAt] = useState<string | null>(null);
  useEffect(() => {
    // The whole address, including the page it has to be typed into.
    //
    // There is no entry in the navigation for the approving page — it is a rare thing to
    // do and does not earn a permanent seat — so this sentence is the only thing that says
    // where to go. "Open the site and sign in" leaves somebody on a home page hunting for
    // a page that is not linked; the path is one word longer and answers it.
    void cloudBase().then((base) => {
      setWhere(`${pretty(base) || hereFallback()}/pair`);
      // Only when the cloud's own address is known. Guessing one and putting it behind a
      // button is worse than not offering the button: a link that goes nowhere is pressed
      // first and believed.
      setApproveAt(base ? `${base.replace(/\/+$/, "")}/pair` : null);
    });
  }, []);

  if (pairing) {
    return (
      <div className="grid gap-3 rounded-md border p-4">
        <p className="text-sm text-muted-foreground">
          <FormattedMessage
            defaultMessage="On a phone or computer with a browser, open {where} and sign in. Then enter this code:"
            description="Instructions above a pairing code"
            values={{ where: <span className="font-medium text-foreground">{where}</span> }}
          />
        </p>
        <p className="text-center font-mono text-3xl tracking-widest select-all">
          {readable(pairing.code)}
        </p>

        {/* The same thing without the typing.
            
            The code exists because somebody usually walks to another device, and there it
            has to be readable and short. But on the phone the common case is that the
            browser is *on this device* — Google refuses the app's webview and accepts
            Chrome — so the whole errand can be one press, with the code carried in the
            address instead of copied by hand.
            
            It opens the system browser rather than following a link: inside the app a link
            would navigate the app, and the page it would replace is this one, which is the
            page waiting for the answer. See `lib/openExternally.ts`.
            
            It prefills and nothing more. The approval still needs a press on the page it
            opens, and that page still names this device before it will do anything —
            somebody talked into opening a link is exactly the risk this flow has, and a
            URL that approved on arrival would be the whole of it. */}
        {approveAt ? (
          <Button
            variant="secondary"
            onClick={() =>
              void openExternally(`${approveAt}?code=${encodeURIComponent(pairing.code)}`)
            }
          >
            <FormattedMessage
              defaultMessage="Open the sign-in page with this code"
              description="Opens the approval page in a real browser, code already filled in"
            />
          </Button>
        ) : null}
        <p className="text-xs text-muted-foreground">
          <FormattedMessage
            defaultMessage="Waiting… this page signs itself in as soon as the code is entered. The code stops working in a few minutes."
            description="Status under a pairing code while waiting for approval"
          />
        </p>
        <Button
          variant="ghost"
          size="sm"
          onClick={() => {
            abort.current?.abort();
            setPairing(null);
          }}
        >
          <FormattedMessage defaultMessage="Cancel" description="Abandons a pairing" />
        </Button>
      </div>
    );
  }

  return (
    <div className="grid gap-2">
      <Button variant="outline" onClick={() => begin.mutate()} disabled={begin.isPending} loading={begin.isPending}>
        <FormattedMessage
          defaultMessage="Sign in using another device"
          description="Starts pairing this device from a browser elsewhere"
        />
      </Button>
      {outcome === "expired" ? (
        <p className="text-sm text-destructive" role="alert">
          <FormattedMessage
            defaultMessage="That code ran out before it was entered. Ask for a new one."
            description="A pairing expired before anybody approved it"
          />
        </p>
      ) : null}
      {begin.isError ? (
        <p className="text-sm text-destructive" role="alert">
          <FormattedMessage
            defaultMessage="This server does not offer signing in from another device. Use your email address instead."
            description="Pairing is not configured on this deployment"
          />
        </p>
      ) : null}
      <p className="text-xs text-muted-foreground">
        {intl.formatMessage({
          defaultMessage:
            "You sign in on a device that has a browser, and this one is let in. Nothing is typed here.",
          description: "What pairing is, under the button that starts it",
        })}
      </p>
    </div>
  );
}

/** An address without its scheme, which is how somebody types one into a phone. */
function pretty(base: string): string {
  return base.replace(/^https?:\/\//, "").replace(/\/+$/, "");
}

/**
 * What to say before the real address is known, and if it never is.
 *
 * This origin where that is meaningful, and otherwise something that sends somebody to look
 * it up. Deliberately vague rather than confidently wrong: an address that cannot help is
 * worse than no address, because it is tried first and believed.
 */
function hereFallback(): string {
  if (typeof window !== "undefined" && window.location.host) return window.location.host;
  return "the steel website";
}

/** Something the person approving will recognise, since it is shown next to the code. */
function deviceName(): string {
  if (typeof navigator === "undefined") return "";
  const ua = navigator.userAgent;
  const model = /Android[^;)]*;\s*([^;)]+)/.exec(ua)?.[1]?.trim();
  return model || (surfaceKind() === "venue" ? "a browser on the venue network" : "this device");
}
