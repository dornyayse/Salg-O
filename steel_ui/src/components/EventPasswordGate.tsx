import { useQuery, useQueryClient } from "@tanstack/react-query";
import { KeyRoundIcon } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { apis } from "@/api/client";
import { DelayedFallback } from "@/components/DelayedFallback";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { eventPassword, rememberEventPassword } from "@/lib/eventPassword";

/**
 * Whether an event wants a password from this browser — the gate's own question, exported so a
 * caller can ask it ahead (the events list's dialog waits for it before it opens).
 */
export function passwordProbe(eventId: string) {
  return {
    queryKey: ["public-event-gate", eventId, eventPassword(eventId) ?? ""],
    queryFn: async () => {
      const response = await apis.online.get<{ id?: string; slug?: string; password_required?: boolean; wrong?: boolean }>(
        `/api/events/${eventId}/public`,
        { validateStatus: (status) => status < 500 },
      );
      return { status: response.status, body: response.data };
    },
    retry: false,
  };
}

/**
 * **A public event behind a password**: asks for it before anything else is drawn — the
 * results page and the competition's own page both stand behind it.
 *
 * The page's own requests carry the password this browser holds for the event
 * (`lib/eventPassword`); a link's `?key=` is remembered first, so following the organiser's
 * link opens the results without a question. Without one — or with one that no longer fits —
 * the server answers "password required", and this asks. Anything else, it steps aside for
 * the page, which says what it always said.
 */
export function EventPasswordGate({
  eventId,
  linkKey,
  title,
  submit: submitLabel,
  children,
}: {
  eventId: string;
  /** The link's `?key=`, when it carried one. */
  linkKey?: string;
  title: ReactNode;
  submit: ReactNode;
  children: ReactNode;
}) {
  const search = { key: linkKey };
  const intl = useIntl();
  const queryClient = useQueryClient();
  // The link's password before the first request, so that request already carries it.
  const [, setTried] = useState(() => {
    if (search.key) rememberEventPassword([eventId], search.key);
    return 0;
  });
  const probe = useQuery(passwordProbe(eventId));
  const [typed, setTyped] = useState("");
  useEffect(() => {
    // Under the id as well as the address's name, for the requests that use the id.
    const body = probe.data?.body;
    const held = eventPassword(eventId);
    if (probe.data?.status === 200 && held && body?.id) rememberEventPassword([body.id, body.slug], held);
  }, [probe.data, eventId]);

  if (probe.isPending) return <DelayedFallback className="py-16" />;
  if (probe.data?.status !== 401 || !probe.data.body?.password_required) return <>{children}</>;
  const wrong = Boolean(probe.data.body.wrong);
  const submit = (e: React.FormEvent) => {
    e.preventDefault();
    if (!typed.trim()) return;
    rememberEventPassword([eventId], typed.trim());
    setTried((n) => n + 1);
    void queryClient.invalidateQueries({ queryKey: ["public-event-gate", eventId] });
  };
  return (
    <form onSubmit={submit} className="mx-auto grid max-w-sm gap-3 py-16 text-center">
      <KeyRoundIcon className="mx-auto size-8 text-muted-foreground" aria-hidden />
      <h1 className="text-lg font-semibold">
        {title}
      </h1>
      <p className="text-sm text-muted-foreground">
        <FormattedMessage
          defaultMessage="The organisers keep this race's results for its own people. Ask them for the password, or for the link that holds it."
          description="Body of the password form on a protected results page"
        />
      </p>
      <Input
        type="password"
        autoFocus
        value={typed}
        onChange={(e) => setTyped(e.target.value)}
        aria-label={intl.formatMessage({ defaultMessage: "Password", description: "Password field on a protected results page" })}
        aria-invalid={wrong || undefined}
      />
      {wrong ? (
        <p role="alert" className="text-sm text-destructive">
          <FormattedMessage defaultMessage="That is not the password." description="Under the password field when the password was wrong" />
        </p>
      ) : null}
      <Button type="submit" disabled={!typed.trim()}>
        {submitLabel}
      </Button>
    </form>
  );
}

