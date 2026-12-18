import { useMutation } from "@tanstack/react-query";
import { createFileRoute, useNavigate } from "@tanstack/react-router";
import { useEffect, useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { approvePairing, describePairing, type PairingRequest, readable } from "@/api/pairing";
import { useAuthUser } from "@/auth/useAuth";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { usePageTitle } from "@/lib/windowTitle";

/**
 * Letting another device into this account.
 *
 * The other half of `components/PairThisDevice.tsx`: a device that cannot sign in shows a
 * code, and this is where somebody who *can* sign in types it.
 *
 * # Two deliberate slownesses
 *
 * The code is looked up and **what it is** shown before anything is approved, because the
 * one risk this design cannot remove by cryptography is somebody being talked into typing a
 * code that is not theirs — "read me the number on your screen" works on people, not on
 * protocols. So the page says what is being let in and makes approving a separate press.
 *
 * And it is not approved from a link. A URL that approves on load can be sent to somebody,
 * which is the same attack with fewer steps.
 */
export const Route = createFileRoute("/pair")({
  head: () => ({ meta: [{ title: "Sign in another device · steel" }] }),
  // Prefilled from a link — a convenience for typing, never consent. Omitted rather than
  // set to undefined, so the key is genuinely optional and linking here needs no search
  // parameters at all: the nav link has none, and the page is mostly arrived at by hand.
  validateSearch: (search: Record<string, unknown>): { code?: string } =>
    typeof search.code === "string" ? { code: search.code } : {},
  component: PairPage,
});

function PairPage() {
  const intl = useIntl();
  usePageTitle([
    intl.formatMessage({
      defaultMessage: "Sign in another device",
      description: "Browser tab title of the device pairing page",
    }),
  ]);
  const navigate = useNavigate();
  const { user, loading } = useAuthUser();
  const search = Route.useSearch();

  useEffect(() => {
    // Signing in is the whole point: an account has to exist before it can be handed over.
    // Carrying the code through the sign-in, so somebody who arrives holding one does not
    // have to find this page again afterwards and read it off the other screen a second
    // time — by which point it may have run out.
    if (!loading && !user) {
      navigate({
        to: "/login",
        search: { next: search.code ? `/pair?code=${encodeURIComponent(search.code)}` : "/pair" },
      });
    }
  }, [user, loading, search.code, navigate]);

  return (
    <div className="mx-auto flex max-w-md flex-col px-6 py-16">
      <Card>
        <CardHeader>
          <CardTitle className="text-2xl">
            <FormattedMessage
              defaultMessage="Sign in another device"
              description="Heading of the pairing approval page"
            />
          </CardTitle>
          <CardDescription>
            <FormattedMessage
              defaultMessage="Enter the code shown on the other device. It will be signed in as you."
              description="Subheading of the pairing approval page"
            />
          </CardDescription>
        </CardHeader>
        <CardContent>{user ? <ApproveForm initial={search.code} /> : null}</CardContent>
      </Card>
    </div>
  );
}

function ApproveForm({ initial }: { initial?: string }) {
  const intl = useIntl();
  const [code, setCode] = useState(initial ?? "");
  const [request, setRequest] = useState<PairingRequest | null>(null);
  const [done, setDone] = useState(false);

  const look = useMutation({
    mutationFn: () => describePairing(code),
    onSuccess: setRequest,
  });
  const approve = useMutation({
    mutationFn: () => approvePairing(code),
    onSuccess: () => setDone(true),
  });

  if (done) {
    return (
      <p className="text-sm">
        <FormattedMessage
          defaultMessage="Done. The other device is signing in now — you can put this away."
          description="Confirmation after approving a pairing"
        />
      </p>
    );
  }

  if (request) {
    return (
      <div className="grid gap-4">
        <div className="rounded-md border p-3 text-sm">
          <p className="font-mono text-lg tracking-widest">{readable(request.code)}</p>
          <p className="mt-1 text-muted-foreground">
            {request.device.name ? (
              <FormattedMessage
                defaultMessage="Asked for by {name}."
                description="Which device asked to be paired"
                values={{ name: <span className="font-medium">{request.device.name}</span> }}
              />
            ) : (
              <FormattedMessage
                defaultMessage="A device that did not say what it is."
                description="A pairing request with no device name"
              />
            )}
          </p>
        </div>
        <p className="text-sm text-muted-foreground">
          <FormattedMessage
            defaultMessage="Only continue if this is a device you are holding. Whoever is using it will be able to do everything you can."
            description="Warning before approving a pairing"
          />
        </p>
        <div className="flex gap-2">
          <Button onClick={() => approve.mutate()} disabled={approve.isPending} loading={approve.isPending}>
            <FormattedMessage
              defaultMessage="Sign that device in"
              description="Confirms a pairing"
            />
          </Button>
          <Button variant="ghost" onClick={() => setRequest(null)}>
            <FormattedMessage
              defaultMessage="No, go back"
              description="Abandons approving a pairing"
            />
          </Button>
        </div>
        {approve.isError ? (
          <p className="text-sm text-destructive" role="alert">
            <FormattedMessage
              defaultMessage="That code could not be used. It may have run out, or already been entered."
              description="Approving a pairing failed"
            />
          </p>
        ) : null}
      </div>
    );
  }

  return (
    <form
      className="grid gap-4"
      onSubmit={(event) => {
        event.preventDefault();
        look.mutate();
      }}
    >
      <div className="grid gap-2">
        <Label htmlFor="pairing-code">
          <FormattedMessage
            defaultMessage="Code from the other device"
            description="Label of the pairing code field"
          />
        </Label>
        <Input
          id="pairing-code"
          value={code}
          autoFocus
          autoCapitalize="characters"
          autoComplete="off"
          spellCheck={false}
          placeholder={intl.formatMessage({
            defaultMessage: "H7K2-QXAB",
            description: "Example of a pairing code",
          })}
          className="font-mono text-lg tracking-widest"
          onChange={(event) => setCode(event.currentTarget.value)}
        />
      </div>
      <Button type="submit" disabled={look.isPending || code.trim().length < 8} loading={look.isPending}>
        <FormattedMessage
          defaultMessage="Continue"
          description="Looks up a pairing code before approving it"
        />
      </Button>
      {look.isError ? (
        <p className="text-sm text-destructive" role="alert">
          <FormattedMessage
            defaultMessage="No device is waiting with that code. Check it, or ask for a new one."
            description="A pairing code was not found"
          />
        </p>
      ) : null}
    </form>
  );
}
