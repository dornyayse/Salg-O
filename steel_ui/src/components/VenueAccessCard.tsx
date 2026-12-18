import { KeyRound, UserPlus } from "lucide-react";
import { useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { canManage, type EventSummary } from "@/api/events";
import {
  useDisableVenueAccess,
  useSetVenueAccess,
  useSetVenuePerson,
  useSetVenueSessionRole,
  useVenueAccess,
  venueHandle,
  type VenueRole,
} from "@/api/venue";
import { heldVenueSession } from "@/api/venue";
import { useConfirm } from "@/components/Confirm";
import { RequestError } from "@/components/RequestError";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";

const ROLES: VenueRole[] = ["viewer", "timekeeper", "manager"];

/**
 * Letting helpers in with one phrase for the race.
 *
 * The organiser sets a phrase, says it out loud, and decides what somebody gets whose
 * name they have not listed. That is the conversation they are having anyway — "you're on
 * download, you're on registration" — put where the software can act on it.
 *
 * Only appears on the machine running the event: the routes behind it are served by
 * steel_app and by nothing else, deliberately, so a phrase said across a car park never
 * becomes a credential on the public internet.
 */
export function VenueAccessCard({ event }: { event: EventSummary }) {
  const intl = useIntl();
  const confirm = useConfirm();
  const access = useVenueAccess(event.id);
  const setAccess = useSetVenueAccess();
  const disable = useDisableVenueAccess();
  const setPerson = useSetVenuePerson();
  const setSessionRole = useSetVenueSessionRole();

  const [passphrase, setPassphrase] = useState("");
  const [defaultRole, setDefaultRole] = useState<VenueRole>("timekeeper");
  const [personName, setPersonName] = useState("");
  const [personRole, setPersonRole] = useState<VenueRole>("manager");

  // The routes are not on the cloud at all, so an error here means "not this machine"
  // rather than "something went wrong". Nothing to show.
  if (!canManage(event.role) || access.isError || !access.data) return null;
  // A helper signed in with the phrase may be a manager of the race, but the terms of
  // their own access are not theirs to change — the server refuses it, and offering
  // buttons that will fail is worse than not offering them.
  if (heldVenueSession()) return null;

  const state = access.data;
  const enabled = Boolean(state.enabled);
  const people = Object.entries(state.people ?? {});

  const save = async (e: React.FormEvent) => {
    e.preventDefault();
    if (enabled) {
      const ok = await confirm({
        title: intl.formatMessage({
          defaultMessage: "Change the passphrase?",
          description: "Title of the rotate-passphrase confirmation",
        }),
        description: intl.formatMessage({
          defaultMessage:
            "Everybody signed in with the old one is signed out at once, and will need the new phrase. Who does what is remembered.",
          description: "Body of the rotate-passphrase confirmation",
        }),
        confirmLabel: intl.formatMessage({
          defaultMessage: "Change it",
          description: "Rotate passphrase button",
        }),
      });
      if (!ok) return;
    }
    setAccess.mutate(
      { eventId: event.id, passphrase, defaultRole },
      { onSuccess: () => setPassphrase("") },
    );
  };

  const stop = async () => {
    const ok = await confirm({
      title: intl.formatMessage({
        defaultMessage: "Stop letting helpers in?",
        description: "Title of the disable-venue-access confirmation",
      }),
      description: intl.formatMessage({
        defaultMessage: "Everybody signed in this way is signed out at once.",
        description: "Body of the disable-venue-access confirmation",
      }),
      confirmLabel: intl.formatMessage({
        defaultMessage: "Stop",
        description: "Disable venue access button",
      }),
      destructive: true,
    });
    if (ok) disable.mutate(event.id);
  };

  return (
    <Card>
      <CardHeader>
        <CardTitle className="flex items-center gap-2">
          <KeyRound className="size-4" aria-hidden />
          <FormattedMessage
            defaultMessage="Helpers at the venue"
            description="Heading of the venue access card"
          />
          {enabled ? (
            <Badge variant="secondary" className="ml-auto">
              <FormattedMessage
                id="venue.signedIn"
                defaultMessage="{count, plural, =0 {nobody signed in} one {# signed in} other {# signed in}}"
                description="How many helpers are signed in"
                values={{ count: state.sessions.length }}
              />
            </Badge>
          ) : null}
        </CardTitle>
        <CardDescription>
          <FormattedMessage
            defaultMessage="One phrase for this race, said out loud to the people helping. They open this machine's address, give a name and the phrase, and can work — no account, no internet. It never works on another race, and never gives anybody ownership."
            description="Explains venue access"
          />
        </CardDescription>
      </CardHeader>

      <CardContent className="grid gap-4">
        <form className="grid gap-3" onSubmit={save}>
          <div className="grid gap-3 sm:grid-cols-2">
            <div className="grid gap-1.5">
              <Label htmlFor="venue-passphrase">
                {enabled ? (
                  <FormattedMessage
                    defaultMessage="New passphrase"
                    description="Passphrase field label when one is already set"
                  />
                ) : (
                  <FormattedMessage
                    defaultMessage="Passphrase"
                    description="Passphrase field label"
                  />
                )}
              </Label>
              <Input
                id="venue-passphrase"
                value={passphrase}
                autoComplete="off"
                placeholder={intl.formatMessage(
                  {
                    defaultMessage: "at least {count} characters — a few short words",
                    description: "Passphrase hint",
                  },
                  { count: state.min_passphrase },
                )}
                onChange={(e) => setPassphrase(e.currentTarget.value)}
              />
            </div>
            <div className="grid gap-1.5">
              <Label htmlFor="venue-default">
                <FormattedMessage
                  defaultMessage="Everybody else can"
                  description="Default role label"
                />
              </Label>
              <select
                id="venue-default"
                className="h-9 cursor-pointer rounded-md border bg-background px-3 text-sm"
                value={defaultRole}
                onChange={(e) => setDefaultRole(e.currentTarget.value as VenueRole)}
              >
                {ROLES.map((role) => (
                  <option key={role} value={role}>
                    {roleLabel(intl, role)}
                  </option>
                ))}
              </select>
            </div>
          </div>
          <div className="flex flex-wrap gap-2">
            <Button type="submit" disabled={setAccess.isPending || !passphrase.trim()} loading={setAccess.isPending}>
              {enabled ? (
                <FormattedMessage
                  defaultMessage="Change the phrase"
                  description="Rotate the passphrase"
                />
              ) : (
                <FormattedMessage
                  defaultMessage="Let helpers in"
                  description="Enable venue access"
                />
              )}
            </Button>
            {enabled ? (
              <Button type="button" variant="ghost" onClick={stop} disabled={disable.isPending} loading={disable.isPending}>
                <FormattedMessage defaultMessage="Stop" description="Disable venue access" />
              </Button>
            ) : null}
          </div>
          <RequestError error={setAccess.error ?? disable.error} />
        </form>

        {enabled ? (
          <>
            <div className="grid gap-2 border-t pt-3">
              <p className="text-sm font-medium">
                <FormattedMessage
                  defaultMessage="People with a role of their own"
                  description="Heading of the venue roster"
                />
              </p>
              {people.length === 0 ? (
                <p className="text-sm text-muted-foreground">
                  <FormattedMessage
                    defaultMessage="Nobody listed — everybody gets what you chose above."
                    description="Empty venue roster"
                  />
                </p>
              ) : (
                <div className="grid gap-1.5">
                  {people.map(([name, role]) => (
                    <div key={name} className="flex flex-wrap items-center gap-2 text-sm">
                      <span className="font-medium">{name}</span>
                      <Badge variant="outline">{roleLabel(intl, role)}</Badge>
                      <Button
                        size="sm"
                        variant="ghost"
                        className="ml-auto"
                        onClick={() =>
                          setPerson.mutate({ eventId: event.id, name, role: null })
                        }
                      >
                        <FormattedMessage
                          defaultMessage="Remove"
                          description="Remove somebody from the venue roster"
                        />
                      </Button>
                    </div>
                  ))}
                </div>
              )}

              <div className="flex flex-wrap items-end gap-2">
                <div className="grid gap-1.5">
                  <Label htmlFor="venue-person">
                    <FormattedMessage defaultMessage="Name" description="Roster name field" />
                  </Label>
                  <Input
                    id="venue-person"
                    className="h-9"
                    value={personName}
                    onChange={(e) => setPersonName(e.currentTarget.value)}
                  />
                </div>
                <select
                  className="h-9 cursor-pointer rounded-md border bg-background px-3 text-sm"
                  value={personRole}
                  onChange={(e) => setPersonRole(e.currentTarget.value as VenueRole)}
                >
                  {ROLES.map((role) => (
                    <option key={role} value={role}>
                      {roleLabel(intl, role)}
                    </option>
                  ))}
                </select>
                <Button
                  variant="outline"
                  disabled={setPerson.isPending || !personName.trim()}
                  loading={setPerson.isPending}
                  onClick={() =>
                    setPerson.mutate(
                      { eventId: event.id, name: personName, role: personRole },
                      { onSuccess: () => setPersonName("") },
                    )
                  }
                >
                  <UserPlus className="size-4" aria-hidden />
                  <FormattedMessage
                    defaultMessage="Give them a role"
                    description="Add somebody to the venue roster"
                  />
                </Button>
              </div>
              <RequestError error={setPerson.error} />
            </div>

            {state.sessions.length > 0 ? (
              <div className="grid gap-1.5 border-t pt-3">
                <p className="text-sm font-medium">
                  <FormattedMessage
                    defaultMessage="Signed in now"
                    description="Heading of the signed-in helpers list"
                  />
                </p>
                <p className="text-xs text-muted-foreground">
                  <FormattedMessage
                    defaultMessage="The digits after each name were given out here, so two people who typed the same name are two people. Changing somebody's role from this list changes that person's only — for as long as they stay signed in."
                    description="Explains the tagged handles and per-session roles"
                  />
                </p>
                {state.sessions.map((session) => (
                  <div key={session.uid} className="flex flex-wrap items-center gap-2 text-sm">
                    <span className="font-mono">{venueHandle(session)}</span>
                    <select
                      aria-label={intl.formatMessage(
                        {
                          defaultMessage: "What {handle} may do",
                          description: "Label of the per-helper role picker",
                        },
                        { handle: venueHandle(session) },
                      )}
                      className="ml-auto h-8 cursor-pointer rounded-md border bg-background px-2 text-sm"
                      value={session.role}
                      disabled={setSessionRole.isPending}
                      onChange={(e) =>
                        setSessionRole.mutate({
                          eventId: event.id,
                          uid: session.uid,
                          role: e.currentTarget.value as VenueRole,
                        })
                      }
                    >
                      {ROLES.map((role) => (
                        <option key={role} value={role}>
                          {roleLabel(intl, role)}
                        </option>
                      ))}
                    </select>
                  </div>
                ))}
                <RequestError error={setSessionRole.error} />
              </div>
            ) : null}
          </>
        ) : null}
      </CardContent>
    </Card>
  );
}

/** What a venue role is called, in words rather than in the API's spelling. */
function roleLabel(intl: ReturnType<typeof useIntl>, role: VenueRole): string {
  switch (role) {
    case "viewer":
      return intl.formatMessage({
        defaultMessage: "watch only",
        description: "Venue role: viewer",
      });
    case "manager":
      return intl.formatMessage({
        defaultMessage: "run the race",
        description: "Venue role: manager",
      });
    default:
      return intl.formatMessage({
        defaultMessage: "record punches and entries",
        description: "Venue role: timekeeper",
      });
  }
}
