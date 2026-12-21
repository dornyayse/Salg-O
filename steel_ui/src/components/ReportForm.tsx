import { Link } from "@tanstack/react-router";
import { useQuery } from "@tanstack/react-query";
import { type FormEvent, type ReactNode, useEffect, useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { reportsAreTaken, sendReport, type ReportKind, type Screenshot, type Sent, DESCRIPTION_AT_MOST, SCREENSHOT_BYTES_AT_MOST, SCREENSHOT_TYPES, SCREENSHOTS_AT_MOST, TITLE_AT_MOST } from "@/api/feedback";
import { ExternalLink } from "@/components/ExternalLink";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { CONTACT_EMAIL, ISSUE_TRACKER_URL } from "@/lib/sourceCode";

const link = "underline underline-offset-4 hover:text-foreground";
const box =
  "w-full rounded-md border border-input bg-transparent px-3 py-2 text-sm shadow-xs outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50";

interface Picked extends Screenshot {
  name: string;
}

/** A file as the form sends it: base64, without the `data:` prefix a reader puts on it. */
function read(file: File): Promise<Picked> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onerror = () => reject(reader.error);
    reader.onload = () => resolve({ name: file.name, type: file.type, data: String(reader.result).replace(/^data:[^,]*,/, "") });
    reader.readAsDataURL(file);
  });
}

/**
 * What is being written, kept for as long as the page is open: the form is in a dialog and on
 * a page of its own, and moving from one to the other — or closing the dialog by mistake —
 * must not lose a paragraph somebody has just typed. In memory only; a report is not something
 * to leave in a browser's storage.
 */
const draft: { kind: ReportKind | null; title: string; description: string; email: string; shots: Picked[] } = {
  kind: null,
  title: "",
  description: "",
  email: "",
  shots: [],
};

/**
 * **The report form itself** — `docs/FEEDBACK.md` — as the dialog (`ReportProblemButton`) and
 * the page (`/support/report`) both show it. `from` is the page the report is about; `title`
 * is the heading, which a dialog gives in its own way.
 */
export function ReportForm({ from, kind: asked, title: heading, onDone }: { from?: string; kind?: ReportKind; title?: ReactNode; onDone?: () => void }) {
  const intl = useIntl();
  const taken = useQuery({ queryKey: ["feedback", "open"], queryFn: reportsAreTaken, staleTime: 60_000 });
  const [kind, setKind] = useState<ReportKind>(asked ?? draft.kind ?? "bug");
  const [title, setTitle] = useState(draft.title);
  const [description, setDescription] = useState(draft.description);
  const [email, setEmail] = useState(draft.email);
  const [website, setWebsite] = useState("");
  const [shots, setShots] = useState<Picked[]>(draft.shots);
  useEffect(() => {
    Object.assign(draft, { kind, title, description, email, shots });
  }, [kind, title, description, email, shots]);
  const [problem, setProblem] = useState<string | null>(null);
  const [sending, setSending] = useState(false);
  const [sent, setSent] = useState<Sent | null>(null);

  const mail = (
    <a className={link} href={`mailto:${CONTACT_EMAIL}`}>
      {CONTACT_EMAIL}
    </a>
  );

  async function pick(files: FileList | null) {
    setProblem(null);
    const room = SCREENSHOTS_AT_MOST - shots.length;
    const chosen = Array.from(files ?? []).slice(0, Math.max(room, 0));
    for (const file of chosen) {
      if (!SCREENSHOT_TYPES.includes(file.type)) {
        setProblem(intl.formatMessage({ defaultMessage: "A screenshot is a PNG, JPEG or WebP picture.", description: "Report form: a file that is not a picture was chosen" }));
        return;
      }
      if (file.size > SCREENSHOT_BYTES_AT_MOST) {
        setProblem(intl.formatMessage({ defaultMessage: "A screenshot may be 2 MB at most.", description: "Report form: a picture that is too large was chosen" }));
        return;
      }
    }
    const read_ = await Promise.all(chosen.map(read));
    setShots((held) => [...held, ...read_].slice(0, SCREENSHOTS_AT_MOST));
  }

  async function submit(event: FormEvent) {
    event.preventDefault();
    if (sending) return;
    setProblem(null);
    setSending(true);
    try {
      const answer = await sendReport(
        { kind, title, description, email: email.trim() || undefined, screenshots: shots.map(({ type, data }) => ({ type, data })), website },
        from,
      );
      Object.assign(draft, { kind: null, title: "", description: "", email: "", shots: [] });
      setSent(answer);
    } catch (error) {
      const status = (error as { response?: { status?: number; data?: unknown } }).response?.status;
      setProblem(
        status === 429
          ? intl.formatMessage({ defaultMessage: "Too many reports from here for now. Try again in an hour, or write to us.", description: "Report form: the hourly limit was reached" })
          : status === 400
            ? intl.formatMessage({ defaultMessage: "The report could not be accepted as it is. Check the title, the description and the address.", description: "Report form: the server refused the report's content" })
            : intl.formatMessage({ defaultMessage: "The report could not be sent. Check the connection and try again, or write to us.", description: "Report form: sending failed" }),
      );
    } finally {
      setSending(false);
    }
  }

  if (sent) {
    return (
      <div className="grid gap-4">
        <p className="text-lg font-semibold tracking-tight">
          <FormattedMessage defaultMessage="Thank you, we have it" description="Report form: heading after a report was sent" />
        </p>
        {sent.id ? (
          <p>
            <FormattedMessage
              defaultMessage="Your report is {id}. It is not public: we read it first. If we take it up, we write it up ourselves on the public board under that number; what you wrote, your screenshots and your address stay with us."
              description="Report form: what happens to a report that was sent; {id} is the ticket number"
              values={{ id: <strong className="font-mono">{sent.id}</strong> }}
            />
          </p>
        ) : null}
        <p className="flex flex-wrap gap-x-4 gap-y-1 text-muted-foreground">
          <ExternalLink className={link} href={ISSUE_TRACKER_URL}>
            <FormattedMessage defaultMessage="The public board" description="Support page: link to the public issue tracker" />
          </ExternalLink>
          <Link className={link} to="/support" onClick={onDone}>
            <FormattedMessage defaultMessage="Help and bug reports" description="Link to the support page" />
          </Link>
        </p>
      </div>
    );
  }

  return (
     <div className="grid gap-6">
      <header className="grid gap-3">
        {heading}
        <p className="text-muted-foreground">
          <FormattedMessage
            defaultMessage="We read every report before anything is published. If we take it up, we write the public ticket ourselves: what you write here, your screenshots and your address are never made public."
            description="Report form: what happens to what is written, said before the form"
          />
        </p>
        <p className="text-muted-foreground">
          <FormattedMessage
            defaultMessage="A security problem does not belong here: write to {mail}."
            description="Report form: where to send a vulnerability instead"
            values={{ mail }}
          />
        </p>
      </header>

      {taken.data === false ? (
        <p className="rounded-md border border-border p-4">
          <FormattedMessage
            defaultMessage="Reports cannot be sent from here just now. Write to {mail} instead."
            description="Report form: shown where the deployment takes no reports or cannot be reached"
            values={{ mail }}
          />
        </p>
      ) : (
        <form className="grid gap-5" onSubmit={submit}>
          <fieldset className="grid gap-1.5">
            <legend className="mb-1.5 text-sm font-medium">
              <FormattedMessage defaultMessage="What is it?" description="Report form: label over the choice between a bug and a request" />
            </legend>
            <div className="flex flex-wrap gap-2">
              <Button type="button" variant={kind === "bug" ? "default" : "outline"} aria-pressed={kind === "bug"} onClick={() => setKind("bug")}>
                <FormattedMessage defaultMessage="Something does not work" description="Report form: the report is a bug" />
              </Button>
              <Button type="button" variant={kind === "feature" ? "default" : "outline"} aria-pressed={kind === "feature"} onClick={() => setKind("feature")}>
                <FormattedMessage defaultMessage="I would like something" description="Report form: the report is a feature request" />
              </Button>
            </div>
          </fieldset>

          <div className="grid gap-1.5">
            <Label htmlFor="report-title">
              <FormattedMessage defaultMessage="In one line" description="Report form: label of the title" />
            </Label>
            <Input id="report-title" required maxLength={TITLE_AT_MOST} value={title} onChange={(e) => setTitle(e.target.value)} />
          </div>

          <div className="grid gap-1.5">
            <Label htmlFor="report-description">
              {kind === "bug" ? (
                <FormattedMessage defaultMessage="What you did, what you expected, and what happened instead" description="Report form: label of a bug's description" />
              ) : (
                <FormattedMessage defaultMessage="What you would like, and what you would use it for" description="Report form: label of a feature request's description" />
              )}
            </Label>
            <textarea
              id="report-description"
              required
              rows={8}
              maxLength={DESCRIPTION_AT_MOST}
              className={`min-h-40 ${box}`}
              value={description}
              onChange={(e) => setDescription(e.target.value)}
            />
            <p className="text-xs text-muted-foreground">
              <FormattedMessage
                defaultMessage="Which race and which screen helps. The version and the kind of device are added for you."
                description="Report form: hint under the description"
              />
            </p>
          </div>

          <div className="grid gap-1.5">
            <Label htmlFor="report-shots">
              <FormattedMessage defaultMessage="Screenshots (up to three)" description="Report form: label of the screenshot picker" />
            </Label>
            {shots.length > 0 ? (
              <ul className="grid gap-1 text-sm">
                {shots.map((shot, at) => (
                  <li key={`${shot.name}-${at}`} className="flex items-center justify-between gap-2 rounded-md border border-border px-3 py-1.5">
                    <span className="truncate">{shot.name}</span>
                    <Button type="button" variant="ghost" size="sm" onClick={() => setShots((held) => held.filter((_, n) => n !== at))}>
                      <FormattedMessage defaultMessage="Remove" description="Report form: takes a chosen screenshot off the report" />
                    </Button>
                  </li>
                ))}
              </ul>
            ) : null}
            {shots.length < SCREENSHOTS_AT_MOST ? (
              <Input
                id="report-shots"
                type="file"
                accept={SCREENSHOT_TYPES.join(",")}
                multiple
                onChange={(e) => {
                  void pick(e.target.files);
                  e.target.value = "";
                }}
              />
            ) : null}
          </div>

          <div className="grid gap-1.5">
            <Label htmlFor="report-email">
              <FormattedMessage defaultMessage="Your email address (if you want an answer)" description="Report form: label of the optional email address" />
            </Label>
            <Input id="report-email" type="email" autoComplete="email" maxLength={254} value={email} onChange={(e) => setEmail(e.target.value)} />
          </div>

          {/* The trap: no person sees or reaches it, and a program that fills in every box does. */}
          <div aria-hidden="true" className="absolute -left-[9999px] h-0 w-0 overflow-hidden">
            <label htmlFor="report-website">Website</label>
            <input id="report-website" name="website" type="text" tabIndex={-1} autoComplete="off" value={website} onChange={(e) => setWebsite(e.target.value)} />
          </div>

          {problem ? (
            <p role="alert" className="rounded-md border border-destructive/50 bg-destructive/5 p-3 text-sm">
              {problem}
            </p>
          ) : null}

          <div>
            <Button type="submit" disabled={sending || !title.trim() || !description.trim()}>
              {sending ? (
                <FormattedMessage defaultMessage="Sending…" description="Report form: the send button while the report is being sent" />
              ) : (
                <FormattedMessage defaultMessage="Send the report" description="Report form: the send button" />
              )}
            </Button>
          </div>
        </form>
      )}
     </div>
  );
}
