import { useNow } from "@/lib/now";
import { CheckIcon, CopyIcon, KeyRoundIcon, TrashIcon } from "lucide-react";
import { type ReactNode, useState } from "react";
import { FormattedMessage, type IntlShape, useIntl } from "react-intl";

import {
  type ApiKeySummary,
  type CreatedApiKey,
  KEY_ROLES,
  type KeyRole,
  useApiKeys,
  useCreateApiKey,
  useMyApiKeys,
  useRevokeApiKey,
} from "@/api/apiKeys";
import { useEvents } from "@/api/events";
import { useUserNames } from "@/api/users";
import { useConfirm } from "@/components/Confirm";
import { RequestError } from "@/components/RequestError";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { API_BASE_URLS } from "@/api/client";
import { onAMachine } from "@/lib/environment";
import { useTimeFormat } from "@/lib/timeFormat";

/** How long a new key lives, in days; `0` is never expiring. */
const LIFETIMES = [7, 30, 90, 365, 0] as const;
const ANY_EVENT = "any";

/**
 * API keys: a person's own (`mine`), with the form that makes one, or every key on the
 * deployment (`all`) for an administrator to withdraw.
 *
 * The secret is shown once, in a panel that stays until dismissed: the server keeps a SHA-256
 * and nothing else, and a key scrolled past is a key withdrawn and reissued in a hurry.
 */
export function ApiKeyCabinet({ scope }: { scope: "mine" | "all" }) {
  return scope === "mine" ? <MyKeys /> : <AllKeys />;
}

function MyKeys() {
  const keys = useMyApiKeys();
  const [minted, setMinted] = useState<CreatedApiKey | null>(null);
  return (
    <div className="grid gap-4">
      <NewKeyForm onMade={setMinted} />
      {minted ? <TheOneSight minted={minted} onDismiss={() => setMinted(null)} /> : null}
      <KeyList keys={keys.data} scope="mine" />
    </div>
  );
}

function AllKeys() {
  const keys = useApiKeys();
  return <KeyList keys={keys.data} scope="all" />;
}

/**
 * Issues a key. `event` starts it limited to that race and named after it — the AI setup
 * dialog on a race's home page — and keeps the race in the picker even when it is not among
 * the recent fifty.
 */
export function NewKeyForm({
  onMade,
  event: forEvent,
  defaultName = "",
}: {
  onMade: (key: CreatedApiKey) => void;
  event?: { id: string; name: string };
  defaultName?: string;
}) {
  const intl = useIntl();
  const create = useCreateApiKey();
  const events = useEvents(onAMachine() ? "local" : "online", { sort: "recent", perPage: 50 });
  const [name, setName] = useState(defaultName);
  const [role, setRole] = useState<KeyRole>("viewer");
  const [lifetime, setLifetime] = useState<number>(90);
  const [eventId, setEventId] = useState<string>(forEvent?.id ?? ANY_EVENT);
  const choices =
    forEvent && !events.data.items.some((e) => e.id === forEvent.id)
      ? [forEvent, ...events.data.items]
      : events.data.items;

  const issue = async (event: React.FormEvent) => {
    event.preventDefault();
    const wanted = name.trim();
    if (!wanted) return;
    const made = await create.mutateAsync({
      name: wanted,
      role,
      event_id: eventId === ANY_EVENT ? undefined : eventId,
      expires_at: lifetime ? new Date(Date.now() + lifetime * 86_400_000).toISOString() : undefined,
    });
    setName(defaultName);
    onMade(made);
  };

  return (
    <form onSubmit={(event) => void issue(event)} className="grid gap-3 rounded-lg border p-4">
      <Input
        value={name}
        maxLength={100}
        onChange={(event) => setName(event.currentTarget.value)}
        placeholder={intl.formatMessage({
          defaultMessage: "What is it for — “Claude”, “club website”",
          description: "Placeholder of the API key name box",
        })}
        aria-label={intl.formatMessage({
          defaultMessage: "Name of the new key",
          description: "Label of the API key name box",
        })}
      />
      <div className="flex flex-wrap gap-2">
        <Field
          label={intl.formatMessage({
            defaultMessage: "May at most",
            description: "Label of the API key role picker",
          })}
        >
          <Select value={role} onValueChange={(value) => setRole(value as KeyRole)}>
            <SelectTrigger className="min-w-44">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {KEY_ROLES.map((r) => (
                <SelectItem key={r} value={r}>
                  {keyRoleLabel(intl, r)}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </Field>
        <Field
          label={intl.formatMessage({
            defaultMessage: "Event",
            description: "Label of the API key event picker",
          })}
        >
          <Select value={eventId} onValueChange={setEventId}>
            <SelectTrigger className="max-w-72 min-w-44">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value={ANY_EVENT}>
                <FormattedMessage
                  defaultMessage="Every event I can open"
                  description="API key not limited to one event"
                />
              </SelectItem>
              {choices.map((e) => (
                <SelectItem key={e.id} value={e.id}>
                  {e.name}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </Field>
        <Field
          label={intl.formatMessage({
            defaultMessage: "Expires",
            description: "Label of the API key lifetime picker",
          })}
        >
          <Select value={String(lifetime)} onValueChange={(value) => setLifetime(Number(value))}>
            <SelectTrigger className="min-w-32">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {LIFETIMES.map((days) => (
                <SelectItem key={days} value={String(days)}>
                  {days ? (
                    <FormattedMessage
                      defaultMessage="in {days} days"
                      description="API key lifetime option"
                      values={{ days }}
                    />
                  ) : (
                    <FormattedMessage defaultMessage="never" description="API key never expires" />
                  )}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </Field>
      </div>
      <div>
        <Button type="submit" disabled={!name.trim() || create.isPending} loading={create.isPending}>
          <KeyRoundIcon className="size-4" aria-hidden />
          <FormattedMessage defaultMessage="Generate key" description="Issues a new API key" />
        </Button>
      </div>
      <RequestError error={create.error} />
    </form>
  );
}

function Field({ label, children }: { label: string; children: ReactNode }) {
  return (
    <label className="grid gap-1 text-xs text-muted-foreground">
      {label}
      {children}
    </label>
  );
}

function KeyList({ keys, scope }: { keys: ApiKeySummary[]; scope: "mine" | "all" }) {
  const intl = useIntl();
  const confirm = useConfirm();
  const revoke = useRevokeApiKey(scope);
  const owners = useUserNames(scope === "all" ? keys.map((k) => k.created_by) : []);

  const withdraw = async (key: ApiKeySummary) => {
    const ok = await confirm({
      title: intl.formatMessage(
        {
          defaultMessage: "Revoke “{name}”?",
          description: "Title of the confirmation for revoking an API key",
        },
        { name: key.name },
      ),
      description: intl.formatMessage({
        defaultMessage:
          "Anything using this key stops working at once, and it cannot be brought back — you would have to issue a new one and change whatever was using it.",
        description: "Body of the confirmation for revoking an API key",
      }),
      confirmLabel: intl.formatMessage({
        defaultMessage: "Revoke",
        description: "Confirming button of the revoke-API-key dialog",
      }),
      destructive: true,
    });
    if (ok) revoke.mutate(key.id);
  };

  if (keys.length === 0) {
    return (
      <div className="rounded-lg border border-dashed p-8 text-center">
        <p className="text-sm text-muted-foreground">
          <FormattedMessage
            defaultMessage="No API keys yet."
            description="Empty state of the API keys list"
          />
        </p>
      </div>
    );
  }
  return (
    <>
      <RequestError error={revoke.error} />
      <ul className="grid gap-2">
        {keys.map((key) => (
          <li key={key.id}>
            <KeyRow
              entry={key}
              owner={scope === "all" ? (owners.nameFor(key.created_by) ?? key.created_by) : null}
              onRevoke={() => void withdraw(key)}
            />
          </li>
        ))}
      </ul>
    </>
  );
}

/**
 * The secret, the once, with how to use it.
 *
 * Stays until it is dismissed rather than fading: this is the only moment the value exists.
 */
function TheOneSight({ minted, onDismiss }: { minted: CreatedApiKey; onDismiss: () => void }) {
  const intl = useIntl();
  const [copied, setCopied] = useState(false);

  const copy = async () => {
    try {
      await navigator.clipboard.writeText(minted.secret);
      setCopied(true);
    } catch {
      // Blocked, or no clipboard on this surface. The value is on screen and selectable.
    }
  };

  return (
    <div className="grid gap-3 rounded-lg border border-primary/40 bg-primary/5 p-4">
      <div>
        <p className="font-medium">
          <FormattedMessage
            defaultMessage="“{name}” is ready — copy it now"
            description="Heading of the panel showing a newly created API key"
            values={{ name: minted.name }}
          />
        </p>
        <p className="mt-1 text-sm text-muted-foreground">
          <FormattedMessage
            defaultMessage="This is the only time it is shown. <app>Salg-O</app> keeps no copy, so if it is lost the only way forward is to revoke this key and issue another."
            description="Warning that a new API key is shown once only"
          />
        </p>
      </div>
      <div className="flex flex-wrap items-center gap-2">
        <code className="min-w-0 flex-1 overflow-x-auto rounded border bg-background px-3 py-2 font-mono text-sm break-all">
          {minted.secret}
        </code>
        <Button type="button" variant="outline" onClick={() => void copy()}>
          {copied ? (
            <CheckIcon className="size-4" aria-hidden />
          ) : (
            <CopyIcon className="size-4" aria-hidden />
          )}
          {copied ? (
            <FormattedMessage defaultMessage="Copied" description="The API key was copied" />
          ) : (
            <FormattedMessage
              defaultMessage="Copy"
              description="Copies the new API key to the clipboard"
            />
          )}
        </Button>
        <Button
          type="button"
          onClick={onDismiss}
          aria-label={intl.formatMessage({
            defaultMessage: "I have saved the key",
            description: "Dismisses the panel showing a new API key",
          })}
        >
          <FormattedMessage
            defaultMessage="Done"
            description="Dismisses the panel showing a new API key"
          />
        </Button>
      </div>
      <ConnectHint secret={minted.secret} />
    </div>
  );
}

/** Where this server is, as an outside program would address it. */
export function serverOrigin(): string {
  if (onAMachine()) return API_BASE_URLS.local;
  return API_BASE_URLS.online || window.location.origin;
}

/** How to put the key to use: an assistant over MCP, or a script over the documented routes. */
function ConnectHint({ secret }: { secret: string }) {
  const origin = serverOrigin().replace(/\/$/, "");
  const command = `claude mcp add --transport http steel ${origin}/api/mcp --header "Authorization: Bearer ${secret}"`;
  return (
    <div className="grid gap-2 text-sm text-muted-foreground">
      <p>
        <FormattedMessage
          defaultMessage="For an AI assistant, add {url} as an MCP server with the key as a bearer token. In Claude Code:"
          description="How to connect an assistant with a new API key"
          values={{ url: <code className="font-mono text-xs">{origin}/api/mcp</code> }}
        />
      </p>
      <code className="overflow-x-auto rounded border bg-background px-3 py-2 font-mono text-xs break-all">
        {command}
      </code>
      <p>
        <FormattedMessage
          defaultMessage="For a script, send {header} with each request; the routes are described at {spec}."
          description="How to use a new API key from a script"
          values={{
            header: <code className="font-mono text-xs">Authorization: Bearer …</code>,
            spec: <code className="font-mono text-xs">{origin}/api/openapi.json</code>,
          }}
        />
      </p>
    </div>
  );
}

function KeyRow({
  entry,
  owner,
  onRevoke,
}: {
  entry: ApiKeySummary;
  owner: string | null;
  onRevoke: () => void;
}) {
  const now = useNow();
  const intl = useIntl();
  const { dateTime } = useTimeFormat();
  const when = (at: string) => {
    const date = new Date(at);
    return Number.isNaN(date.getTime()) ? at : dateTime(date);
  };
  const expired = entry.expires_at !== null && new Date(entry.expires_at).getTime() <= now;
  return (
    <div className="flex min-w-0 flex-wrap items-center gap-3 rounded-md border px-3 py-2">
      <div className="min-w-0 flex-1">
        <p className="flex flex-wrap items-center gap-2 font-medium">
          <span className="truncate">{entry.name}</span>
          <Badge variant="outline">
            {entry.role ? (
              keyRoleLabel(intl, entry.role)
            ) : (
              <FormattedMessage
                defaultMessage="opens nothing"
                description="Badge on an API key made before keys were checked"
              />
            )}
          </Badge>
          {entry.event_id ? (
            <Badge variant="outline">
              <FormattedMessage defaultMessage="one event" description="Badge on an API key limited to one event" />
            </Badge>
          ) : null}
          {expired ? (
            <Badge variant="destructive">
              <FormattedMessage defaultMessage="expired" description="Badge on an expired API key" />
            </Badge>
          ) : null}
        </p>
        <p className="truncate font-mono text-xs text-muted-foreground">{entry.prefix}</p>
        <p className="text-xs text-muted-foreground">
          {owner ? (
            <FormattedMessage
              defaultMessage="Acts as {owner}. "
              description="Who an API key acts as, on the administrators' list"
              values={{ owner }}
            />
          ) : null}
          <FormattedMessage
            defaultMessage="Made {made}."
            description="When an API key was made"
            values={{ made: when(entry.created_at) }}
          />{" "}
          {entry.expires_at && !expired ? (
            <FormattedMessage
              defaultMessage="Expires {at}."
              description="When an API key expires"
              values={{ at: when(entry.expires_at) }}
            />
          ) : null}{" "}
          {entry.last_used_at ? (
            <FormattedMessage
              defaultMessage="Last used {at}."
              description="When an API key was last used"
              values={{ at: when(entry.last_used_at) }}
            />
          ) : (
            <FormattedMessage defaultMessage="Never used." description="An API key nobody has used" />
          )}
        </p>
      </div>
      <Button type="button" variant="outline" size="sm" onClick={onRevoke}>
        <TrashIcon className="size-4" aria-hidden />
        <FormattedMessage defaultMessage="Revoke" description="Withdraws an API key" />
      </Button>
    </div>
  );
}

/** What a key's ceiling is called, in words rather than in the API's spelling. */
function keyRoleLabel(intl: IntlShape, role: KeyRole): string {
  switch (role) {
    case "viewer":
      return intl.formatMessage({ defaultMessage: "read only", description: "API key role: viewer" });
    case "timekeeper":
      return intl.formatMessage({
        defaultMessage: "record punches and entries",
        description: "API key role: timekeeper",
      });
    default:
      return intl.formatMessage({ defaultMessage: "run the race", description: "API key role: manager" });
  }
}
