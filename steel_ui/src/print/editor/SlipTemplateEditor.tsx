import { useStateFrom } from "@/lib/useStateFrom";
import { useEffect, useMemo, useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { RequestError } from "@/components/RequestError";
import { Button } from "@/components/ui/button";
import { cloneDoc, defaultDoc, type SlipDoc } from "@/print/doc";
import { docToHtmlTemplate } from "@/print/docToHtml";
import { SAMPLE } from "@/print/editor/sample";
import { SlipEditor } from "@/print/editor/SlipEditor";
import { SlipPreview, type PreviewTab } from "@/print/editor/SlipPreview";
import { slipDocWords } from "@/print/labels";
import { type StoredTemplate, slipOf } from "@/print/template";

/** A slip as it is saved: the document and the HTML compiled from it, or HTML alone. */
export interface SavedSlip {
  html: string;
  doc?: SlipDoc;
}

/**
 * One slip, drawn: the document editor (or the hand-written HTML it was before slips were
 * documents), a draft saved as a whole, and undo. Used wherever a slip is kept — the format's
 * template, a preset's, a competition's own — so they cannot draw differently.
 */
export function SlipTemplateEditor({
  stored,
  onSave,
  saving,
  error,
  actions,
  onDirtyChange,
}: {
  stored: StoredTemplate;
  onSave: (slip: SavedSlip) => void;
  saving: boolean;
  error?: unknown;
  /** More buttons beside Save — a way back to what this slip is based on, say. */
  actions?: React.ReactNode;
  onDirtyChange?: (dirty: boolean) => void;
}) {
  const intl = useIntl();
  // The built-in slip as it prints for this reader: in their language. Saving it makes the
  // labels the club's own, in the language they were saved in.
  const words = useMemo(() => slipDocWords(intl), [intl]);
  const parsed = useMemo(() => slipOf(stored, words), [stored, words]);
  // The draft is the document being drawn. Held whole rather than block by block, because
  // saving is one write and undoing is putting the stored one back.
  // The stored copy wins when it changes under this — after a save, or a reset — so what is
  // on screen is never something that is no longer stored.
  const [draft, setDraft] = useStateFrom<SlipDoc | null>(parsed.kind === "doc" ? cloneDoc(parsed.doc) : null, parsed);
  const [html, setHtml] = useStateFrom(stored.html);

  const dirty =
    draft !== null
      ? JSON.stringify(draft) !== JSON.stringify(parsed.kind === "doc" ? parsed.doc : null)
      : html !== stored.html;
  useEffect(() => onDirtyChange?.(dirty), [dirty, onDirtyChange]);

  return (
    <div className="grid gap-3">
      {draft !== null ? (
        <SlipEditor doc={draft} onChange={setDraft} />
      ) : (
        <HandWritten html={html} onChange={setHtml} onDraw={() => setDraft(defaultDoc(words))} />
      )}
      <div className="flex flex-wrap items-center gap-2">
        <Button
          size="sm"
          disabled={!dirty || saving}
          loading={saving}
          onClick={() => onSave(draft !== null ? { html: docToHtmlTemplate(draft), doc: draft } : { html })}
        >
          <FormattedMessage defaultMessage="Save" description="Saves a print template" />
        </Button>
        {dirty ? (
          <Button
            size="sm"
            variant="ghost"
            onClick={() => {
              setDraft(parsed.kind === "doc" ? cloneDoc(parsed.doc) : null);
              setHtml(stored.html);
            }}
          >
            <FormattedMessage defaultMessage="Undo changes" description="Discards unsaved edits to a print template" />
          </Button>
        ) : null}
        {actions}
        {error ? <RequestError error={error} /> : null}
      </div>
    </div>
  );
}

/**
 * A template somebody wrote as HTML, before slips were documents.
 *
 * Kept exactly as it was, and **never converted**: the conversion is lossy, and one that ran
 * by itself would change the paper handed out without anybody asking. Starting again from the
 * default document is offered, and is a decision somebody makes with a button.
 */
function HandWritten({
  html,
  onChange,
  onDraw,
}: {
  html: string;
  onChange: (html: string) => void;
  onDraw: () => void;
}) {
  const intl = useIntl();
  const [tab, setTab] = useState<PreviewTab>("paper");
  return (
    <div className="grid gap-3 lg:grid-cols-2">
      <div className="grid gap-2">
        <textarea
          value={html}
          onChange={(event) => onChange(event.currentTarget.value)}
          spellCheck={false}
          className="h-96 w-full rounded-md border bg-transparent p-3 font-mono text-xs"
          aria-label={intl.formatMessage({
            defaultMessage: "The template's HTML",
            description: "Label of the print template text box",
          })}
        />
        <p className="text-xs text-muted-foreground">
          <FormattedMessage
            defaultMessage="This one was written as HTML. It still prints, and the thermal printer falls back to its built-in layout for it. Drawing it instead gives one layout for both papers — and replaces what is in the box."
            description="Explains a hand-written HTML print template and what drawing it costs"
          />
        </p>
        <div>
          <Button size="sm" variant="outline" onClick={onDraw}>
            <FormattedMessage
              defaultMessage="Draw it instead"
              description="Starts a hand-written HTML template again as a document"
            />
          </Button>
        </div>
      </div>
      <SlipPreview slip={{ kind: "html", html }} data={SAMPLE} tab={tab} onTab={setTab} />
    </div>
  );
}
