import { useStateFrom } from "@/lib/useStateFrom";
import { useQuery } from "@tanstack/react-query";
import { createFileRoute, Link, useParams } from "@tanstack/react-router";
import { ExternalLinkIcon, ImageIcon, PlusIcon, Trash2Icon, UploadIcon } from "lucide-react";
import { useRef, useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import {
  DOCUMENT_EXTENSIONS,
  type EntryPeriod,
  type EventInfo,
  MAX_DOCUMENT_BYTES,
  type NamedLink,
  type RoundInfo,
  type Venue,
  eventLogoUrl,
  useDeleteDocument,
  useSetEventInfo,
  useSetEventLogo,
  useUpdateDocument,
  useUploadDocument,
} from "@/api/eventInfo";
import { useCloudBase } from "@/api/acting";
import { canManage, useEvent } from "@/api/events";
import { onCloud } from "@/api/orgs";
import type { PublicEvent } from "@/api/publicEvents";
import { useConfirm } from "@/components/Confirm";
import { changedHighlight, DraftScope, useDraftSection } from "@/components/DraftSave";
import { EventLinksCard } from "@/components/EventLinks";
import { EventNameCard } from "@/components/EventName";
import { RequestError } from "@/components/RequestError";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { eventParams } from "@/lib/eventLinks";
import { cn } from "@/lib/utils";

export const Route = createFileRoute("/events/$eventId/page")({
  component: RacePageEditor,
});

/** Radix holds no empty value, so "the whole race" needs a stand-in. */
const WHOLE = "__race__";

/**
 * What the race's public page says beyond its name and days (`docs/RACE_PAGE.md`): venues,
 * entry periods, links and documents — managers'. Kept by the deployment, whose page it is.
 */
function RacePageEditor() {
  const { eventId } = useParams({ from: "/events/$eventId/page" });
  const { data: summary } = useEvent(eventId);
  const page = useQuery({
    queryKey: ["public-event", "cloud", summary.id],
    queryFn: async () => (await (await onCloud()).get<PublicEvent>(`/api/events/${encodeURIComponent(summary.id)}/public`)).data,
  });

  if (!canManage(summary.role)) {
    return (
      <p className="text-sm text-muted-foreground">
        <FormattedMessage
          defaultMessage="Only managers and owners can change what the competition's page says."
          description="Race page editor: shown to somebody who may not change it"
        />
      </p>
    );
  }
  if (page.isError) return <RequestError error={page.error} />;
  if (!page.data) return null;
  const rounds = page.data.rounds ?? [];
  return (
    <div className="grid gap-4">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div>
          <h1 className="text-xl font-semibold">
            <FormattedMessage defaultMessage="Competition page" description="Race page editor: heading" />
          </h1>
          <p className="max-w-prose text-sm text-muted-foreground">
            <FormattedMessage
              defaultMessage="What the competition's public page shows beside its name, dates, organisers and rounds. Each part is optional and shows only when filled in."
              description="Race page editor: what it is for"
            />
          </p>
        </div>
        <Button asChild variant="outline">
          <Link to="/events/$eventId/info" params={eventParams(summary)} target="_blank">
            <ExternalLinkIcon aria-hidden />
            <FormattedMessage defaultMessage="Open the page" description="Race page editor: opens the public page" />
          </Link>
        </Button>
      </div>
      {/* **One Save for the page**: the name, the venues, periods and links, and the external
          links are one draft. The logo and the documents are files, uploaded or removed as
          they are chosen. */}
      <DraftScope>
        {/* Its name first: the first thing the page says. */}
        <EventNameCard event={summary} />
        <LogoCard eventId={summary.id} version={page.data.logo ?? null} />
        <InfoForm eventId={summary.id} stored={page.data.info ?? {}} rounds={rounds} />
        {/* Where the race is found elsewhere — shown on its page like the rest of this. */}
        <EventLinksCard event={summary} />
        <DocumentsCard eventId={summary.id} page={page.data} rounds={rounds} />
      </DraftScope>
    </div>
  );
}

/** The race's logo: shown beside its name on its page. Its shape is kept. */
function LogoCard({ eventId, version }: { eventId: string; version: string | null }) {
  const set = useSetEventLogo();
  const base = useCloudBase();
  const input = useRef<HTMLInputElement>(null);
  const src = eventLogoUrl(base, eventId, version);
  return (
    <Card>
      <CardHeader>
        <CardTitle>
          <FormattedMessage defaultMessage="Logo" description="Organisation settings: heading of the logo card" />
        </CardTitle>
        <CardDescription>
          <FormattedMessage
            defaultMessage="Shown beside the competition's name on its page. PNG with a transparent background works best."
            description="Race page editor: what the logo is for"
          />
        </CardDescription>
      </CardHeader>
      <CardContent className="flex flex-wrap items-center gap-4">
        {src ? (
          <img src={src} alt="" className="size-20 rounded-xl border bg-white object-contain p-1.5" />
        ) : (
          <span aria-hidden className="grid size-20 place-items-center rounded-xl border border-dashed text-muted-foreground">
            <ImageIcon className="size-6" />
          </span>
        )}
        <input
          ref={input}
          type="file"
          accept="image/png,image/jpeg,image/webp"
          className="hidden"
          onChange={(e) => {
            const file = e.currentTarget.files?.[0];
            if (file) set.mutate({ eventId, file });
            e.currentTarget.value = "";
          }}
        />
        <Button type="button" variant="outline" disabled={set.isPending} loading={set.isPending} onClick={() => input.current?.click()}>
          <UploadIcon aria-hidden />
          <FormattedMessage defaultMessage="Upload a logo" description="Organisation settings: choose a logo to upload" />
        </Button>
        {src ? (
          <Button type="button" variant="ghost" disabled={set.isPending} onClick={() => set.mutate({ eventId, file: null })}>
            <Trash2Icon aria-hidden />
            <FormattedMessage defaultMessage="Remove" description="Profile: remove the uploaded picture" />
          </Button>
        ) : null}
        {set.isError ? <RequestError error={set.error} /> : null}
      </CardContent>
    </Card>
  );
}

function RoundPicker({ value, onChange, rounds, id }: { value?: string | null; onChange: (v: string | null) => void; rounds: RoundInfo[]; id?: string }) {
  const intl = useIntl();
  if (rounds.length < 2) return null;
  return (
    <Select value={value || WHOLE} onValueChange={(v) => onChange(v === WHOLE ? null : v)}>
      <SelectTrigger id={id} className="w-full sm:w-44" aria-label={intl.formatMessage({ defaultMessage: "For", description: "Race page editor: which round an entry belongs to" })}>
        <SelectValue />
      </SelectTrigger>
      <SelectContent>
        <SelectItem value={WHOLE}>
          {intl.formatMessage({ defaultMessage: "The whole race", description: "Race page: things that belong to the race rather than one round" })}
        </SelectItem>
        {rounds.map((r) => (
          <SelectItem key={r.id} value={r.id}>
            {r.name}
          </SelectItem>
        ))}
      </SelectContent>
    </Select>
  );
}

function RemoveButton({ onClick }: { onClick: () => void }) {
  const intl = useIntl();
  return (
    <Button
      type="button"
      variant="ghost"
      size="icon"
      className="shrink-0"
      aria-label={intl.formatMessage({ defaultMessage: "Remove", description: "Profile: remove the uploaded picture" })}
      onClick={onClick}
    >
      <Trash2Icon aria-hidden />
    </Button>
  );
}

/** "47.918028, 19.914333" pasted into either box fills both — what a map's "copy coordinates" gives. */
function splitCoordinates(value: string): [string, string] | null {
  const m = value.trim().match(/^(-?\d+(?:[.,]\d+)?)\s*[,;\s]\s*(-?\d+(?:[.,]\d+)?)$/);
  return m ? [m[1], m[2]] : null;
}

/** Whether a row differs from the one saved in its place — a new row always does. */
function differs(row: unknown, saved: unknown): boolean {
  return JSON.stringify(row) !== JSON.stringify(saved);
}

function InfoForm({ eventId, stored, rounds }: { eventId: string; stored: EventInfo; rounds: RoundInfo[] }) {
  const intl = useIntl();
  const save = useSetEventInfo();
  // The draft follows what is stored whenever that changes underneath (after a save). Keyed on
  // the content: the caller's `?? {}` is a new object every render.
  const storedKey = JSON.stringify(stored);
  const [venues, setVenues] = useStateFrom<Venue[]>(stored.venues ?? [], storedKey);
  const [periods, setPeriods] = useStateFrom<EntryPeriod[]>(stored.entry_periods ?? [], storedKey);
  const [links, setLinks] = useStateFrom<NamedLink[]>(stored.links ?? [], storedKey);
  const draft: EventInfo = { venues, entry_periods: periods, links };
  const dirty =
    JSON.stringify(draft) !==
    JSON.stringify({ venues: stored.venues ?? [], entry_periods: stored.entry_periods ?? [], links: stored.links ?? [] });
  const venue = (i: number, change: Partial<Venue>) => setVenues((all) => all.map((v, j) => (j === i ? { ...v, ...change } : v)));
  const coordinates = (i: number, field: "lat" | "lon", value: string) => {
    const both = splitCoordinates(value);
    venue(i, both ? { lat: both[0], lon: both[1] } : { [field]: value });
  };

  // Saved with the rest of the page (`DraftScope`).
  useDraftSection("info", {
    dirty,
    save: () => save.mutateAsync({ eventId, info: draft }),
    discard: () => {
      setVenues(stored.venues ?? []);
      setPeriods(stored.entry_periods ?? []);
      setLinks(stored.links ?? []);
    },
  });

  return (
    <div className="grid gap-4">
      <Card>
        <CardHeader>
          <CardTitle>
            <FormattedMessage defaultMessage="Venues" description="Race page: heading over its venues" />
          </CardTitle>
          <CardDescription>
            <FormattedMessage
              defaultMessage="Where the race, or each round, is held. Paste coordinates copied from a map (“47.918, 19.914”) into either box."
              description="Race page editor: what the venues are and how to give a position"
            />
          </CardDescription>
        </CardHeader>
        <CardContent className="grid gap-3">
          {venues.map((v, i) => (
            <div key={i} className={cn("grid gap-2 rounded-lg border p-3", changedHighlight(differs(v, stored.venues?.[i])))}>
              <div className="flex flex-wrap items-center gap-2">
                <RoundPicker value={v.round} onChange={(round) => venue(i, { round })} rounds={rounds} />
                <Input
                  className="min-w-40 flex-1"
                  value={v.name}
                  maxLength={120}
                  placeholder={intl.formatMessage({ defaultMessage: "Name (Galyatető)", description: "Race page editor: a venue's name" })}
                  onChange={(e) => venue(i, { name: e.target.value })}
                />
                <RemoveButton onClick={() => setVenues((all) => all.filter((_, j) => j !== i))} />
              </div>
              <Input
                value={v.address ?? ""}
                maxLength={300}
                placeholder={intl.formatMessage({ defaultMessage: "Address", description: "Race page editor: a venue's address" })}
                onChange={(e) => venue(i, { address: e.target.value })}
              />
              <div className="flex flex-wrap gap-2">
                <Input
                  className="w-40 font-mono"
                  inputMode="decimal"
                  value={v.lat ?? ""}
                  placeholder={intl.formatMessage({ defaultMessage: "Latitude", description: "Race page editor: a venue's latitude" })}
                  onChange={(e) => coordinates(i, "lat", e.target.value)}
                />
                <Input
                  className="w-40 font-mono"
                  inputMode="decimal"
                  value={v.lon ?? ""}
                  placeholder={intl.formatMessage({ defaultMessage: "Longitude", description: "Race page editor: a venue's longitude" })}
                  onChange={(e) => coordinates(i, "lon", e.target.value)}
                />
              </div>
            </div>
          ))}
          <div>
            <Button type="button" variant="outline" size="sm" onClick={() => setVenues((all) => [...all, { name: "" }])}>
              <PlusIcon aria-hidden />
              <FormattedMessage defaultMessage="Add a venue" description="Race page editor: add a venue" />
            </Button>
          </div>
        </CardContent>
      </Card>

      <Card>
        <CardHeader>
          <CardTitle>
            <FormattedMessage defaultMessage="Entry periods" description="Race page: heading over its entry periods" />
          </CardTitle>
          <CardDescription>
            <FormattedMessage
              defaultMessage="When entries open and close at each price. The one under way is marked on the page."
              description="Race page editor: what the entry periods are"
            />
          </CardDescription>
        </CardHeader>
        <CardContent className="grid gap-2">
          {periods.map((p, i) => (
            <div key={i} className={cn("-mx-2 flex flex-wrap items-center gap-2 rounded-md px-2 py-1", changedHighlight(differs(p, stored.entry_periods?.[i])))}>
              <Input
                className="min-w-36 flex-1"
                value={p.name}
                maxLength={80}
                placeholder={intl.formatMessage({ defaultMessage: "Name (Alapáras)", description: "Race page editor: an entry period's name" })}
                onChange={(e) => setPeriods((all) => all.map((x, j) => (j === i ? { ...x, name: e.target.value } : x)))}
              />
              <Input
                type="datetime-local"
                className="w-52"
                value={p.from}
                aria-label={intl.formatMessage({ defaultMessage: "From", description: "Race page editor: when an entry period opens" })}
                onChange={(e) => setPeriods((all) => all.map((x, j) => (j === i ? { ...x, from: e.target.value } : x)))}
              />
              <Input
                type="datetime-local"
                className="w-52"
                value={p.to}
                aria-label={intl.formatMessage({ defaultMessage: "Until", description: "Race page editor: when an entry period closes" })}
                onChange={(e) => setPeriods((all) => all.map((x, j) => (j === i ? { ...x, to: e.target.value } : x)))}
              />
              <RemoveButton onClick={() => setPeriods((all) => all.filter((_, j) => j !== i))} />
            </div>
          ))}
          <div>
            <Button type="button" variant="outline" size="sm" onClick={() => setPeriods((all) => [...all, { name: "", from: "", to: "" }])}>
              <PlusIcon aria-hidden />
              <FormattedMessage defaultMessage="Add a period" description="Race page editor: add an entry period" />
            </Button>
          </div>
        </CardContent>
      </Card>

      <Card>
        <CardHeader>
          <CardTitle>
            <FormattedMessage defaultMessage="Links" description="Race page: heading over its links" />
          </CardTitle>
          <CardDescription>
            <FormattedMessage
              defaultMessage="Anything else worth a link: a round's Livelox, terrain photos, an old map. The race's Livelox, MTFSZ Admin and e-nevezés pages are set in Settings."
              description="Race page editor: what the links are"
            />
          </CardDescription>
        </CardHeader>
        <CardContent className="grid gap-2">
          {links.map((l, i) => (
            <div key={i} className={cn("-mx-2 flex flex-wrap items-center gap-2 rounded-md px-2 py-1", changedHighlight(differs(l, stored.links?.[i])))}>
              <RoundPicker value={l.round} onChange={(round) => setLinks((all) => all.map((x, j) => (j === i ? { ...x, round } : x)))} rounds={rounds} />
              <Input
                className="min-w-36 flex-1"
                value={l.title}
                maxLength={120}
                placeholder={intl.formatMessage({ defaultMessage: "Name (Terepfotók)", description: "Race page editor: a link's name" })}
                onChange={(e) => setLinks((all) => all.map((x, j) => (j === i ? { ...x, title: e.target.value } : x)))}
              />
              <Input
                type="url"
                className="min-w-48 flex-[2]"
                value={l.url}
                placeholder="https://"
                onChange={(e) => setLinks((all) => all.map((x, j) => (j === i ? { ...x, url: e.target.value } : x)))}
              />
              <RemoveButton onClick={() => setLinks((all) => all.filter((_, j) => j !== i))} />
            </div>
          ))}
          <div>
            <Button type="button" variant="outline" size="sm" onClick={() => setLinks((all) => [...all, { title: "", url: "" }])}>
              <PlusIcon aria-hidden />
              <FormattedMessage defaultMessage="Add a link" description="Race page editor: add a link" />
            </Button>
          </div>
        </CardContent>
      </Card>

      {save.isError ? <RequestError error={save.error} /> : null}
    </div>
  );
}

function DocumentsCard({ eventId, page, rounds }: { eventId: string; page: PublicEvent; rounds: RoundInfo[] }) {
  const intl = useIntl();
  const confirm = useConfirm();
  const upload = useUploadDocument();
  const update = useUpdateDocument();
  const remove = useDeleteDocument();
  const input = useRef<HTMLInputElement>(null);
  const [file, setFile] = useState<File | null>(null);
  const [title, setTitle] = useState("");
  const [round, setRound] = useState<string | null>(null);
  const tooBig = file ? file.size > MAX_DOCUMENT_BYTES : false;
  const documents = page.documents ?? [];
  const roundName = (id?: string | null) => rounds.find((r) => r.id === id)?.name;

  return (
    <Card>
      <CardHeader>
        <CardTitle>
          <FormattedMessage defaultMessage="Documents" description="Race page: heading over its documents" />
        </CardTitle>
        <CardDescription>
          <FormattedMessage
            defaultMessage="The bulletin, final details, maps of the finish area: PDF or picture, at most 20 MB each. Anybody who may read the competition can open them."
            description="Race page editor: what documents are, and who sees them"
          />
        </CardDescription>
      </CardHeader>
      <CardContent className="grid gap-3">
        {documents.length ? (
          <ul className="divide-y rounded-lg border">
            {documents.map((d) => (
              <li key={d.id} className="flex flex-wrap items-center gap-2 px-3 py-2">
                <Input
                  className="min-w-40 flex-1"
                  defaultValue={d.title}
                  maxLength={200}
                  aria-label={intl.formatMessage({ defaultMessage: "Document name", description: "Race page editor: a document's name" })}
                  onBlur={(e) => {
                    if (e.target.value.trim() !== d.title) update.mutate({ eventId, documentId: d.id, title: e.target.value });
                  }}
                />
                <RoundPicker value={d.round} onChange={(r) => update.mutate({ eventId, documentId: d.id, round: r ?? "" })} rounds={rounds} />
                <span className="w-full truncate text-xs text-muted-foreground sm:w-auto">
                  {d.name}
                  {roundName(d.round) && rounds.length < 2 ? ` · ${roundName(d.round)}` : ""}
                </span>
                <RemoveButton
                  onClick={async () => {
                    const ok = await confirm({
                      title: intl.formatMessage(
                        { defaultMessage: "Remove {name}?", description: "Race page editor: confirm removing a document" },
                        { name: d.title },
                      ),
                      description: intl.formatMessage({
                        defaultMessage: "It disappears from the competition's page, and its file is deleted.",
                        description: "Race page editor: what removing a document does",
                      }),
                      confirmLabel: intl.formatMessage({ defaultMessage: "Remove", description: "Profile: remove the uploaded picture" }),
                      destructive: true,
                    });
                    if (ok) remove.mutate({ eventId, documentId: d.id });
                  }}
                />
              </li>
            ))}
          </ul>
        ) : null}
        <div className="grid gap-2 rounded-lg border border-dashed p-3">
          <Label>
            <FormattedMessage defaultMessage="Upload a document" description="Race page editor: heading of the upload form" />
          </Label>
          <input
            ref={input}
            type="file"
            accept={DOCUMENT_EXTENSIONS.map((e) => `.${e}`).join(",")}
            className="text-sm"
            onChange={(e) => {
              const chosen = e.currentTarget.files?.[0] ?? null;
              setFile(chosen);
              if (chosen && !title) setTitle(chosen.name.replace(/\.[^.]+$/, ""));
            }}
          />
          <div className="flex flex-wrap items-center gap-2">
            <Input
              className="min-w-40 flex-1"
              value={title}
              maxLength={200}
              placeholder={intl.formatMessage({ defaultMessage: "Name (Versenykiírás)", description: "Race page editor: an uploaded document's name" })}
              onChange={(e) => setTitle(e.target.value)}
            />
            <RoundPicker value={round} onChange={setRound} rounds={rounds} />
            <Button
              type="button"
              disabled={!file || tooBig || upload.isPending}
              loading={upload.isPending}
              onClick={() =>
                file &&
                upload.mutate(
                  { eventId, file, title, round },
                  {
                    onSuccess: () => {
                      setFile(null);
                      setTitle("");
                      if (input.current) input.current.value = "";
                    },
                  },
                )
              }
            >
              <UploadIcon aria-hidden />
              <FormattedMessage defaultMessage="Upload" description="Race page editor: uploads the chosen document" />
            </Button>
          </div>
          {tooBig ? (
            <p className="text-sm text-destructive">
              <FormattedMessage defaultMessage="This file is over 20 MB." description="Race page editor: the chosen file is too large" />
            </p>
          ) : null}
          {upload.isError ? <RequestError error={upload.error} /> : null}
        </div>
      </CardContent>
    </Card>
  );
}
