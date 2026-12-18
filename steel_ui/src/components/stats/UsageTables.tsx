/**
 * What people did: writes by command, controls pressed, screens opened. Counted from the
 * requests themselves and from the pages' journal reports; `docs/STATISTICS.md`.
 */
import { useState, type ReactNode } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import type { StatsUsage } from "@/api/stats";
import {
  DataTable,
  DataTableBody,
  DataTableCell,
  DataTableHead,
  DataTableHeader,
  DataTableRow,
} from "@/components/DataTable";
import { Button } from "@/components/ui/button";

import { SectionHeading } from "./ReportView";

/** Rows shown before "Show all". */
const FIRST_ROWS = 15;

export function UsageTables({
  commands,
  presses,
  screens,
}: {
  commands: StatsUsage[];
  presses: StatsUsage[];
  screens: StatsUsage[];
}) {
  return (
    <>
      <SectionHeading>
        <FormattedMessage defaultMessage="What people did" description="Statistics heading: command and screen usage" />
      </SectionHeading>
      {commands.length + presses.length + screens.length === 0 ? (
        <p className="text-sm text-muted-foreground">
          <FormattedMessage defaultMessage="Nothing done here yet." description="Usage tables empty state" />
        </p>
      ) : (
        <>
          <UsageTable
            title={<FormattedMessage defaultMessage="Commands" description="Usage table: writes by command" />}
            rows={commands}
            failures
          />
          <UsageTable
            title={<FormattedMessage defaultMessage="Pressed" description="Usage table: controls pressed" />}
            rows={presses}
          />
          <UsageTable
            title={<FormattedMessage defaultMessage="Screens opened" description="Usage table: screens visited" />}
            rows={screens}
          />
        </>
      )}
    </>
  );
}

function UsageTable({ title, rows, failures = false }: { title: ReactNode; rows: StatsUsage[]; failures?: boolean }) {
  const intl = useIntl();
  const [all, setAll] = useState(false);
  if (rows.length === 0) return null;
  const shown = all ? rows : rows.slice(0, FIRST_ROWS);
  return (
    <div className="grid gap-2">
      <p className="text-sm font-medium">{title}</p>
      <DataTable>
        <DataTableHead>
          <DataTableHeader>
            <FormattedMessage defaultMessage="What" description="Usage column: command, control or screen" />
          </DataTableHeader>
          <DataTableHeader className="w-20" align="end">
            <FormattedMessage defaultMessage="Times" description="Usage column: how many times" />
          </DataTableHeader>
          {failures && (
            <DataTableHeader className="w-20" align="end">
              <FormattedMessage defaultMessage="Failed" description="Usage column: how many failed" />
            </DataTableHeader>
          )}
          <DataTableHeader className="hidden w-20 sm:table-cell" align="end">
            <FormattedMessage defaultMessage="People" description="Usage column: distinct users" />
          </DataTableHeader>
        </DataTableHead>
        <DataTableBody>
          {shown.map((row) => (
            <DataTableRow key={row.name}>
              <DataTableCell>
                <span className="block font-mono text-xs [overflow-wrap:anywhere]">{row.name}</span>
              </DataTableCell>
              <DataTableCell align="end" className="tabular-nums">
                {intl.formatNumber(row.count)}
              </DataTableCell>
              {failures && (
                <DataTableCell align="end" className={row.failed > 0 ? "tabular-nums text-destructive" : "tabular-nums"}>
                  {intl.formatNumber(row.failed)}
                </DataTableCell>
              )}
              <DataTableCell align="end" className="hidden tabular-nums sm:table-cell">
                {intl.formatNumber(row.users)}
              </DataTableCell>
            </DataTableRow>
          ))}
        </DataTableBody>
      </DataTable>
      {rows.length > FIRST_ROWS && (
        <Button type="button" variant="ghost" size="sm" className="justify-self-start" onClick={() => setAll(!all)}>
          {all ? (
            <FormattedMessage defaultMessage="Show fewer" description="Usage table: collapse the list" />
          ) : (
            <FormattedMessage
              defaultMessage="Show all {count}"
              description="Usage table: expand the list"
              values={{ count: rows.length }}
            />
          )}
        </Button>
      )}
    </div>
  );
}
