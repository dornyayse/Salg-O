import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { CircleAlertIcon, CircleCheckIcon, CircleDashedIcon, CircleDotIcon } from "lucide-react";
import { useIntl } from "react-intl";

import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { eventParams } from "@/lib/eventLinks";
import { useNow } from "@/lib/now";
import { cn } from "@/lib/utils";

import { useFormatHost } from "../context";

/** One thing to do, or done — `steel_formats::multiday::tasks`. */
interface Task {
  id: string;
  state: "done" | "next" | "warn" | "later";
  message: string;
  values?: Record<string, string | number>;
  /** The screen it is done on. */
  page: string;
  /** `2026-11-18`: the day it should be done by. */
  due?: string;
}

const LOOK = {
  done: { icon: CircleCheckIcon, tone: "text-primary", text: "text-muted-foreground" },
  next: { icon: CircleDotIcon, tone: "text-primary", text: "font-medium" },
  warn: { icon: CircleAlertIcon, tone: "text-amber-600 dark:text-amber-400", text: "font-medium" },
  later: { icon: CircleDashedIcon, tone: "text-muted-foreground", text: "text-muted-foreground" },
} as const;

/**
 * **What is next**, on the page an organiser lands on: the preparations in the order they are
 * done, each a way to where it is done. Worked out by the format from what the event holds, so a
 * list drawn and then joined by a late entry says so here.
 */
export function Tasks() {
  const { api, event, t } = useFormatHost();
  const intl = useIntl();
  // The day, not the minute: what is asked again when it turns.
  const now = new Date(useNow(60_000));
  const today = `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, "0")}-${String(now.getDate()).padStart(2, "0")}`;
  const tasks = useQuery({
    queryKey: ["event-runs", event.id, "tasks", today],
    queryFn: () => api.call<Task[]>("tasks", { today }),
    staleTime: 5_000,
  });
  const items = tasks.data ?? [];
  if (items.length === 0) return null;
  const open = items.filter((task) => task.state === "next" || task.state === "warn").length;
  return (
    <Card>
      <CardHeader>
        <CardTitle className="flex items-baseline gap-2">
          {t("To do")}
          <span className="text-sm font-normal text-muted-foreground">
            {open > 0 ? t("{count} now", { count: open }) : t("nothing right now")}
          </span>
        </CardTitle>
      </CardHeader>
      <CardContent>
        <ul className="grid">
          {items.map((task) => {
            const { icon: Icon, tone, text } = LOOK[task.state];
            const late = task.due !== undefined && task.due < today;
            return (
              <li key={task.id} className={cn("border-b last:border-0", task.state === "warn" && "rounded-md bg-amber-50 dark:bg-amber-950/30")}>
                <Link
                  to="/events/$eventId/stage/$stageId"
                  params={{ ...eventParams(event), stageId: task.page }}
                  className="flex min-h-11 items-center gap-3 rounded-md px-2 py-2 text-sm hover:bg-accent"
                >
                  <Icon className={cn("size-5 shrink-0", tone)} aria-hidden />
                  <span className={cn("min-w-0 flex-1", text)}>{t(task.message, task.values)}</span>
                  {task.due ? (
                    <span className={cn("shrink-0 text-xs text-muted-foreground", late && "font-medium text-red-600 dark:text-red-400")}>
                      {t("by {date}", { date: intl.formatDate(`${task.due}T12:00:00`, { month: "short", day: "numeric" }) })}
                    </span>
                  ) : null}
                </Link>
              </li>
            );
          })}
        </ul>
      </CardContent>
    </Card>
  );
}
