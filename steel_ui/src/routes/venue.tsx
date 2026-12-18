import { onAMachine } from "@/lib/environment";
import { createFileRoute } from "@tanstack/react-router";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { API_BASE_URLS } from "@/api/client";
import { heldVenueSession, holdVenueSession, venueHandle, venueSignIn } from "@/api/venue";
import { RequestError } from "@/components/RequestError";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { usePageTitle } from "@/lib/windowTitle";

export const Route = createFileRoute("/venue")({
  component: VenuePage,
});

/**
 * Signing in to help with a race, with no account and no internet.
 *
 * The whole point is that somebody at a venue can be useful in thirty seconds: they open
 * the address the organiser read out, pick the race, type their name and the phrase they
 * were told, and they are working. No email, no password to invent, nothing to verify
 * against a server that is not reachable from a forest.
 *
 * The name is not a claim about identity and this page does not pretend otherwise — it is
 * what the race's own history will call the changes this person makes.
 */
function VenuePage() {
  const intl = useIntl();
  usePageTitle([
    intl.formatMessage({
      defaultMessage: "Help at a race",
      description: "Browser tab title of the venue sign-in page, where a helper joins a race with a phrase",
    }),
  ]);
  const held = heldVenueSession();
  const [eventId, setEventId] = useState("");
  const [name, setName] = useState("");
  const [passphrase, setPassphrase] = useState("");
  const [error, setError] = useState<unknown>(null);
  const [busy, setBusy] = useState(false);

  // Only the events whose organiser turned this on, from the machine serving the page.
  const open = useQuery({
    queryKey: ["venue-open-events"],
    retry: false,
    queryFn: async () => {
      const base = (API_BASE_URLS.online ?? "").replace(/\/$/, "");
      const response = await fetch(`${base}/api/venue/events`);
      if (!response.ok) throw new Error("no venue sign-in here");
      return (await response.json()) as { id: string; name: string }[];
    },
  });

  const events = open.data ?? [];
  const chosen = eventId || (events.length === 1 ? events[0].id : "");

  const submit = async (e: React.FormEvent) => {
    e.preventDefault();
    setBusy(true);
    try {
      const session = await venueSignIn(chosen, name, passphrase);
      // Reloads, so every open query picks the token up.
      holdVenueSession({ ...session, eventId: chosen });
    } catch (err) {
      setError(err);
    } finally {
      setBusy(false);
    }
  };

  if (held) {
    return (
      <div className="mx-auto max-w-lg px-6 py-16">
        <Card>
          <CardHeader>
            <CardTitle>
              <FormattedMessage
                defaultMessage="You are signed in as {handle}"
                description="Heading when a venue session is already held"
                values={{ handle: <span className="font-mono">{venueHandle(held)}</span> }}
              />
            </CardTitle>
            <CardDescription>
              <FormattedMessage
                defaultMessage="Your role on this race is {role}. The three digits are yours for today — they are what tells you apart from anybody else who gave the same name. This lasts until the organiser changes the phrase, or the day ends."
                description="Explains an existing venue session"
                values={{ role: held.role }}
              />
            </CardDescription>
          </CardHeader>
          <CardContent className="flex flex-wrap gap-2">
            <a
              href={`/events/${held.eventId}`}
              className="inline-flex h-9 items-center rounded-md bg-primary px-4 text-sm font-medium text-primary-foreground"
            >
              <FormattedMessage defaultMessage="Go to the race" description="Link to the event" />
            </a>
            <Button variant="outline" onClick={() => holdVenueSession(null)}>
              <FormattedMessage defaultMessage="Sign out" description="Drop the venue session" />
            </Button>
          </CardContent>
        </Card>
      </div>
    );
  }

  // A browser talking only to the cloud cannot do this at all: the routes exist on the
  // machine at the venue and nowhere else. Saying so beats a form that always fails.
  if (!onAMachine() && !open.isLoading && events.length === 0) {
    return (
      <div className="mx-auto max-w-lg px-6 py-16">
        <Card>
          <CardHeader>
            <CardTitle>
              <FormattedMessage
                defaultMessage="Not here"
                description="Heading when venue sign-in is not offered"
              />
            </CardTitle>
            <CardDescription>
              <FormattedMessage
                defaultMessage="Signing in with a race passphrase works on the machine running that race, on the venue's own network. Open the address the organiser gave you."
                description="Explains that venue sign-in is only on the app"
              />
            </CardDescription>
          </CardHeader>
        </Card>
      </div>
    );
  }

  return (
    <div className="mx-auto max-w-lg px-6 py-16">
      <Card>
        <CardHeader>
          <CardTitle>
            <FormattedMessage
              defaultMessage="Help with a race"
              description="Heading of the venue sign-in page"
            />
          </CardTitle>
          <CardDescription>
            <FormattedMessage
              defaultMessage="Your name, and the phrase the organiser told you. No account and no internet needed — this is the machine running the race."
              description="Explains venue sign-in"
            />
          </CardDescription>
        </CardHeader>
        <CardContent>
          <form className="grid gap-4" onSubmit={submit}>
            {events.length > 1 ? (
              <div className="grid gap-1.5">
                <Label>
                  <FormattedMessage defaultMessage="Which race" description="Race picker label" />
                </Label>
                <div className="grid gap-1.5">
                  {events.map((event) => (
                    <label key={event.id} className="flex cursor-pointer items-center gap-2 text-sm">
                      <input
                        type="radio"
                        name="event"
                        checked={chosen === event.id}
                        onChange={() => setEventId(event.id)}
                      />
                      {event.name}
                    </label>
                  ))}
                </div>
              </div>
            ) : null}

            <div className="grid gap-1.5">
              <Label htmlFor="venue-name">
                <FormattedMessage defaultMessage="Your name" description="Name field label" />
              </Label>
              <Input
                id="venue-name"
                value={name}
                required
                autoComplete="name"
                placeholder={intl.formatMessage({
                  defaultMessage: "so the race knows who did what",
                  description: "Name field hint",
                })}
                onChange={(e) => setName(e.currentTarget.value)}
              />
              <p className="text-xs text-muted-foreground">
                <FormattedMessage
                  defaultMessage="You will be given three digits with it — {example} — so that two people with the same name are not one person in the race's history."
                  description="Explains the issued tag"
                  values={{ example: <span className="font-mono">Anna#546</span> }}
                />
              </p>
            </div>

            <div className="grid gap-1.5">
              <Label htmlFor="venue-phrase">
                <FormattedMessage
                  defaultMessage="Race passphrase"
                  description="Passphrase field label"
                />
              </Label>
              <Input
                id="venue-phrase"
                type="password"
                value={passphrase}
                required
                autoComplete="off"
                onChange={(e) => setPassphrase(e.currentTarget.value)}
              />
            </div>

            <Button type="submit" disabled={busy || !name.trim() || !passphrase || !chosen} loading={busy}>
              <FormattedMessage defaultMessage="Start helping" description="Venue sign-in button" />
            </Button>
            <RequestError error={error} />
          </form>
        </CardContent>
      </Card>
    </div>
  );
}
