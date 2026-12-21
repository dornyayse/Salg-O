import { createFileRoute } from "@tanstack/react-router";
import { FormattedMessage } from "react-intl";

import type { ReportKind } from "@/api/feedback";
import { ReportForm } from "@/components/ReportForm";

/**
 * **The report form** — `docs/FEEDBACK.md`. What is written here goes to the team's tracker,
 * visible to the team only; if it is taken up, somebody on the team writes the public ticket
 * themselves. So the page promises, before anything is sent, that the reporter's own words,
 * pictures and address are never published — which is what `steel_event::feedback` and the
 * rule in the tracker then keep.
 *
 * `from` is the page the reporter came from. The form is `components/ReportForm.tsx`, which the
 * bar's button shows in a dialog; this is the same form with room around it, and where that
 * dialog expands to.
 */
export const Route = createFileRoute("/support_/report")({
  validateSearch: (search: Record<string, unknown>): { from?: string; kind?: ReportKind } => ({
    ...(typeof search.from === "string" && search.from ? { from: search.from } : {}),
    ...(search.kind === "feature" || search.kind === "bug" ? { kind: search.kind } : {}),
  }),
  head: () => ({ meta: [{ title: "Hibabejelentés · Report a problem · Salg-O" }] }),
  component: ReportPage,
});

function ReportPage() {
  const { from, kind } = Route.useSearch();
  return (
    <div className="page-width py-10">
      <div className="max-w-2xl">
        <ReportForm
          from={from}
          kind={kind}
          title={
            <h1 className="text-2xl font-bold tracking-tight">
              <FormattedMessage defaultMessage="Report a problem, or ask for something" description="Report form: page heading" />
            </h1>
          }
        />
      </div>
    </div>
  );
}
