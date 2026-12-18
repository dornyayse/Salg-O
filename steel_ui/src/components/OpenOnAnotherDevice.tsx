import { Check, Copy, Smartphone } from "lucide-react";
import { useState } from "react";
import { FormattedMessage } from "react-intl";

import { servedByApp } from "@/api/client";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";

/**
 * The address other people on the venue's network open to work on this race.
 *
 * The cheapest way to put more hands on a race: no installer, no second copy of the data,
 * and everything they type goes to the machine that is running the event because it *is*
 * that machine's server. But it only happens if somebody can read the address out — so
 * this shows it, in the app that has it, in a size that survives being read across a tent.
 *
 * Rendered only in a steel_app, and only when the machine knows its own address: bound to
 * loopback, or on a machine with no network, there is nothing to offer and this says
 * nothing rather than offering something that will not work.
 */
export function OpenOnAnotherDevice() {
  const marker = servedByApp();
  const [copied, setCopied] = useState(false);
  if (!marker?.lan) return null;

  const copy = async () => {
    try {
      // Only in a secure context, which `http://192.168…` is not — so a failure here is
      // the ordinary case on the very network this is for, and the address stays on
      // screen to be typed.
      await navigator.clipboard?.writeText(marker.lan);
      setCopied(true);
      setTimeout(() => setCopied(false), 2000);
    } catch {
      setCopied(false);
    }
  };

  return (
    <Card>
      <CardHeader>
        <CardTitle className="flex items-center gap-2">
          <Smartphone className="size-4" aria-hidden />
          <FormattedMessage
            defaultMessage="Work on this race from another device"
            description="Heading of the LAN address card"
          />
        </CardTitle>
        <CardDescription>
          <FormattedMessage
            defaultMessage="Anybody on this network can open this address, sign in, and get these same screens. Nothing to install, and what they type goes straight to this machine."
            description="Explains what the LAN address is for"
          />
        </CardDescription>
      </CardHeader>
      <CardContent className="flex flex-wrap items-center gap-3">
        {/* Big and monospaced: this gets read aloud across a tent and typed into a phone
            with cold hands. */}
        <code className="rounded-md border bg-muted px-3 py-2 font-mono text-lg tracking-tight">
          {marker.lan}
        </code>
        <Button variant="outline" size="sm" onClick={copy}>
          {copied ? <Check className="size-4" aria-hidden /> : <Copy className="size-4" aria-hidden />}
          {copied ? (
            <FormattedMessage defaultMessage="Copied" description="Address copied confirmation" />
          ) : (
            <FormattedMessage defaultMessage="Copy" description="Copy the address" />
          )}
        </Button>
      </CardContent>
    </Card>
  );
}
