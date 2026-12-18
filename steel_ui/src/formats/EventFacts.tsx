import { Link } from "@tanstack/react-router";
import { PlusIcon, XIcon } from "lucide-react";
import { type ReactNode, useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { type EventSummary, useChangeDemoExpiry, useDemoExpiry } from "@/api/events";
import { changedHighlight } from "@/components/DraftSave";
import { OrganisersPicker, useOrganiserChoices } from "@/components/OrganisersPicker";
import { QrCodeButton } from "@/components/QrCodeButton";
import { RequestError } from "@/components/RequestError";
import { READ, SAID } from "@/components/settings/SettingSentences";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { eventParams } from "@/lib/eventLinks";
import { makeEventPassword } from "@/lib/eventPassword";
import { cn } from "@/lib/utils";

/** Three ways to be seen: "protected" is public with a password (`steel_event::event_password`). */
export type Shown = "public" | "private" | "protected";

/** What a competition is besides its settings, as the page's draft has it. */
export interface Identity {
  visibility: Shown;
  demo: boolean;
  passwords: string[];
  organisers: string[];
}

/**
 * **What the race is besides its settings, in sentences**: who puts it on, who can see it, whether
 * it is a demo, and whose slip it prints. Part of the settings page's one draft.
 */
export function EventFacts({ summary, now, savedPasswords, changed, onChange, canManage, owner }: {
  summary: EventSummary;
  now: Identity;
  savedPasswords: string[];
  changed: Record<"visibility" | "demo" | "organisers", boolean>;
  onChange: (patch: Partial<Identity>) => void;
  canManage: boolean;
  /** Who can see it and whether it is a demo are an owner's to say. */
  owner: boolean;
}) {
  const intl = useIntl();
  const clubs = useOrganiserChoices();
  const [open, setOpen] = useState<"organisers" | "passwords" | null>(null);
  const names = now.organisers.map((id) => clubs.find((o) => o.id === id)?.name ?? "…");
  const shown: Record<Shown, string> = {
    private: intl.formatMessage({ defaultMessage: "is seen by those with a role on it alone", description: "After 'The race': its visibility" }),
    public: intl.formatMessage({ defaultMessage: "can be seen by anybody signed in", description: "After 'The race': its visibility" }),
    protected: intl.formatMessage({ defaultMessage: "can be seen with a password", description: "After 'The race': its visibility" }),
  };
  const kinds = {
    real: intl.formatMessage({ defaultMessage: "a real race", description: "After 'It is': not a demo" }),
    demo: intl.formatMessage({ defaultMessage: "a demo to practise on", description: "After 'It is': a demo" }),
  };
  return (
    <div className="grid gap-2 border-t pt-4 text-base leading-8">
      <p className={mark(changed.organisers)}>
        <FormattedMessage
          defaultMessage="Put on by {organisers}."
          description="A race's settings in sentences: the clubs organising it"
          values={{
            organisers: (
              <Press disabled={!canManage} onPress={() => setOpen("organisers")}>
                {names.join(", ") || <FormattedMessage defaultMessage="nobody named yet" description="In place of a race's organisers, where it has none" />}
              </Press>
            ),
          }}
        />
      </p>
      <div className={mark(changed.visibility || changed.demo)}>
        <p>
          <FormattedMessage
            defaultMessage="The race {seen}. It is {kind}."
            description="A race's settings in sentences: who can see it, and whether it is a demo"
            values={{
              seen: (
                <Choice
                  label={intl.formatMessage({ defaultMessage: "Visibility", description: "Label of the visibility cards on the competition settings" })}
                  disabled={!owner}
                  value={now.visibility}
                  options={(["private", "public", "protected"] as const).filter((v) => v === "private" || !summary.local_only).map((v) => [v, shown[v]])}
                  onChange={(visibility) => {
                    // A password to start from, the first time: nobody has to invent one.
                    const first = visibility === "protected" && now.passwords.length === 0;
                    onChange({ visibility: visibility as Shown, ...(first ? { passwords: [makeEventPassword()] } : {}) });
                    if (visibility === "protected") setOpen("passwords");
                  }}
                />
              ),
              kind: (
                <Choice
                  label={intl.formatMessage({ defaultMessage: "Demo event", description: "Title of the card switching an event between demo and real" })}
                  disabled={!owner}
                  value={now.demo ? "demo" : "real"}
                  options={[["real", kinds.real], ["demo", kinds.demo]]}
                  onChange={(kind) => onChange({ demo: kind === "demo" })}
                />
              ),
            }}
          />
          {now.visibility === "protected" && owner ? (
            <>
              {" "}
              <Press onPress={() => setOpen("passwords")}>
                <FormattedMessage
                  defaultMessage="{count, plural, =0 {No password yet} one {One password} other {# passwords}}"
                  description="A race seen with a password: how many there are; opens them"
                  values={{ count: now.passwords.filter((p) => p.trim()).length }}
                />
              </Press>
              {"."}
            </>
          ) : null}
        </p>
        {canManage && !owner ? (
          <p className="text-xs leading-5 text-muted-foreground">
            <FormattedMessage
              defaultMessage="Only an owner can change who can read the competition, or whether it is a demo."
              description="Under the visibility and demo cards for somebody who is not an owner"
            />
          </p>
        ) : null}
      </div>
      {summary.demo && !changed.demo ? <DemoExpiryCard eventId={summary.id} canManage={canManage} /> : null}
      <p>
        <FormattedMessage
          defaultMessage="Its slip is {slip}."
          description="A race's settings in sentences: what is printed at card reading"
          values={{
            slip: (
              <Link to="/events/$eventId/print-template" params={eventParams(summary)} disabled={!canManage} className={canManage ? SAID : READ}>
                {summary.print_template ? (
                  <FormattedMessage defaultMessage="its own" description="After 'Its slip is': the competition has a slip of its own" />
                ) : (
                  <FormattedMessage defaultMessage="the usual one" description="After 'Its slip is': the format's" />
                )}
              </Link>
            ),
          }}
        />
      </p>

      <FactDialog
        open={open === "organisers"}
        onClose={() => setOpen(null)}
        title={<FormattedMessage defaultMessage="Organisers" description="Label of the organisers picker in the create-event form" />}
        about={
          <FormattedMessage
            defaultMessage="The clubs putting the race on, as its pages name them. Who may do what is set on the access page; changing the organisers does not change it."
            description="Competition settings: what the organisers field does, and does not"
          />
        }
      >
        <OrganisersPicker id="settings-organisers" value={now.organisers} onChange={(organisers) => onChange({ organisers })} />
      </FactDialog>
      <FactDialog
        open={open === "passwords"}
        onClose={() => setOpen(null)}
        title={<FormattedMessage defaultMessage="Password" description="Title of the event password dialog" />}
        about={<FormattedMessage defaultMessage="Saved with the other settings, by the Save button on the page." description="Under the title of a settings card's own settings dialog" />}
      >
        <PasswordFields slug={summary.slug} passwords={now.passwords} saved={savedPasswords} onChange={(passwords) => onChange({ passwords })} />
      </FactDialog>
    </div>
  );
}

const mark = (changed: boolean) => cn("-mx-2 rounded-md px-2", changedHighlight(changed));

/** An answer that opens something. */
function Press({ onPress, disabled = false, children }: { onPress: () => void; disabled?: boolean; children: ReactNode }) {
  return disabled ? (
    <b className={READ}>{children}</b>
  ) : (
    <button type="button" className={cn(SAID, "cursor-pointer text-left")} onClick={onPress}>
      {children}
    </button>
  );
}

/** An answer out of a few, in a sentence: a native list over the words (`SettingSentences`). */
function Choice({ label, value, options, onChange, disabled }: {
  label: string;
  value: string;
  options: [string, string][];
  onChange: (value: string) => void;
  disabled: boolean;
}) {
  const said = options.find(([v]) => v === value)?.[1] ?? value;
  if (disabled) return <b className={READ}>{said}</b>;
  return (
    <span className={SAID}>
      <span aria-hidden>{said}</span>
      <select
        aria-label={label}
        className="absolute inset-0 size-full cursor-pointer opacity-0"
        value={value}
        onChange={(e) => onChange(e.currentTarget.value)}
      >
        {options.map(([v, text]) => (
          <option key={v} value={v}>
            {text}
          </option>
        ))}
      </select>
    </span>
  );
}

/** Edits the page's draft: closing keeps what was typed, and the page's Save saves it. */
function FactDialog({ open, onClose, title, about, children }: { open: boolean; onClose: () => void; title: ReactNode; about: ReactNode; children: ReactNode }) {
  return (
    <Dialog open={open} onOpenChange={(next) => (next ? null : onClose())}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{title}</DialogTitle>
          <DialogDescription>{about}</DialogDescription>
        </DialogHeader>
        {children}
        <DialogFooter>
          <Button type="button" onClick={onClose}>
            <FormattedMessage defaultMessage="Done" description="Closes a settings card's own settings dialog, keeping what was typed" />
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

/**
 * The event's passwords, each with the results link that carries it — what an organiser sends
 * to a club. A link is to what is **saved**: a password typed and not saved has none yet.
 */
function PasswordFields({
  slug,
  passwords,
  saved,
  onChange,
}: {
  slug: string;
  passwords: string[];
  saved: string[];
  onChange: (next: string[]) => void;
}) {
  const intl = useIntl();
  const [copied, setCopied] = useState<number | null>(null);
  const linkOf = (password: string) =>
    `${window.location.origin}/events/${slug}/results?key=${encodeURIComponent(password)}`;
  const copy = async (i: number, link: string) => {
    try {
      await navigator.clipboard.writeText(link);
      setCopied(i);
      setTimeout(() => setCopied(null), 2000);
    } catch {
      // No clipboard here: the box is selectable, and selected on focus.
    }
  };
  const set = (i: number, value: string) => onChange(passwords.map((p, j) => (j === i ? value : p)));
  return (
    <div className="grid gap-4">
      <p className="text-xs text-muted-foreground">
        <FormattedMessage
          defaultMessage="Any of these opens the results. Give each group its own, and one can be taken back without changing the others'."
          description="Above the list of event passwords"
        />
      </p>
      {passwords.map((password, i) => {
        const isSaved = saved.includes(password.trim()) && password.trim() !== "";
        return (
          <div key={i} className="grid gap-1.5 rounded-md border p-3">
            <div className="flex gap-2">
              <Input
                value={password}
                onChange={(e) => set(i, e.target.value)}
                autoComplete="off"
                aria-label={intl.formatMessage(
                  { defaultMessage: "Password {n}", description: "Label of one event password in the list" },
                  { n: i + 1 },
                )}
              />
              <Button
                type="button"
                variant="ghost"
                size="icon"
                disabled={passwords.length === 1}
                onClick={() => onChange(passwords.filter((_, j) => j !== i))}
                aria-label={intl.formatMessage({ defaultMessage: "Remove this password", description: "Removes one event password" })}
              >
                <XIcon />
              </Button>
            </div>
            {isSaved ? (
              <div className="flex gap-2">
                <Input readOnly value={linkOf(password.trim())} onFocus={(e) => e.currentTarget.select()} className="text-xs" />
                <Button type="button" variant="outline" onClick={() => void copy(i, linkOf(password.trim()))}>
                  {copied === i
                    ? intl.formatMessage({ defaultMessage: "Copied", description: "After copying the results link" })
                    : intl.formatMessage({ defaultMessage: "Copy", description: "Copies the results link with the password" })}
                </Button>
                <QrCodeButton
                  text={linkOf(password.trim())}
                  title={intl.formatMessage(
                    { defaultMessage: "Results with the password {password}", description: "Title of the QR code of a results link carrying a password" },
                    { password: password.trim() },
                  )}
                  fileName={`${slug}-${password.trim()}`.replace(/[^A-Za-z0-9-]+/g, "-")}
                />
              </div>
            ) : (
              <p className="text-xs text-muted-foreground">
                <FormattedMessage
                  defaultMessage="Its link comes once it is saved."
                  description="Under an event password that is not saved yet"
                />
              </p>
            )}
          </div>
        );
      })}
      <div className="flex flex-wrap items-center justify-between gap-2">
        <Button type="button" variant="outline" onClick={() => onChange([...passwords, makeEventPassword()])}>
          <PlusIcon />
          <FormattedMessage defaultMessage="Add a password" description="Adds another event password" />
        </Button>
        <span className="text-xs text-muted-foreground">
          <FormattedMessage
            defaultMessage="A link opens the results without asking; anybody given it can pass it on."
            description="Under the list of event passwords"
          />
        </span>
      </div>
    </div>
  );
}

/**
 * When a demo deletes itself, and the ways to put that off (`steel_event::demo_expiry`): a week
 * or a month more from now, or never. Shown for a saved demo where the deployment answers.
 */
function DemoExpiryCard({ eventId, canManage }: { eventId: string; canManage: boolean }) {
  const intl = useIntl();
  const expiry = useDemoExpiry(eventId, true);
  const change = useChangeDemoExpiry(eventId);
  const data = expiry.data;
  if (!data?.demo) return null;
  const when = data.deletes_at
    ? intl.formatDate(new Date(data.deletes_at), { year: "numeric", month: "long", day: "numeric", hour: "2-digit", minute: "2-digit" })
    : null;
  return (
    <div className="grid gap-2 rounded-md border border-dashed p-3 text-sm">
      <p className="font-medium">
        <FormattedMessage defaultMessage="Automatic deletion" description="Heading of a demo's self-deletion card" />
      </p>
      <p className="text-muted-foreground">
        {data.forever ? (
          <FormattedMessage
            defaultMessage="This demo is kept: it is not deleted by itself."
            description="A demo whose automatic deletion is switched off"
          />
        ) : (
          <FormattedMessage
            defaultMessage="A demo is deleted {days} days after its last change. This one goes on {when}, unless it is changed or extended before then."
            description="When a demo deletes itself"
            values={{ days: data.lifetime_days, when: <strong className="text-foreground">{when}</strong> }}
          />
        )}
      </p>
      {canManage ? (
        <div className="flex flex-wrap gap-2">
          {!data.forever ? (
            <>
              <Button type="button" size="sm" variant="outline" disabled={change.isPending} onClick={() => change.mutate({ extend_days: 7 })}>
                <FormattedMessage defaultMessage="Keep a week more" description="Extends a demo's life by 7 days from now" />
              </Button>
              <Button type="button" size="sm" variant="outline" disabled={change.isPending} onClick={() => change.mutate({ extend_days: 30 })}>
                <FormattedMessage defaultMessage="Keep a month more" description="Extends a demo's life by 30 days from now" />
              </Button>
              <Button type="button" size="sm" variant="ghost" disabled={change.isPending} onClick={() => change.mutate({ forever: true })}>
                <FormattedMessage defaultMessage="Never delete it" description="Switches a demo's automatic deletion off" />
              </Button>
            </>
          ) : (
            <Button type="button" size="sm" variant="outline" disabled={change.isPending} onClick={() => change.mutate({ forever: false })}>
              <FormattedMessage defaultMessage="Delete it automatically again" description="Switches a demo's automatic deletion back on" />
            </Button>
          )}
        </div>
      ) : null}
      {change.isError ? <RequestError error={change.error} /> : null}
    </div>
  );
}
