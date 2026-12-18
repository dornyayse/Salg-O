import { useNow } from "@/lib/now";
import { KeyRound } from "lucide-react";
import { useState } from "react";
import { FormattedMessage, FormattedRelativeTime, useIntl } from "react-intl";

import { useMachinePass, useSignThisMachineIn } from "@/api/venue";
import { RequestError } from "@/components/RequestError";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";

/**
 * Signs this machine in to the one running the race, with the race's phrase, so it goes on
 * copying once its account token lapses with no internet to renew it.
 * `docs/OFFLINE_TAKEOVER.md`, *How a machine signs in*.
 */
export function MachinePass({ eventId, machine }: { eventId: string; machine: string }) {
  const intl = useIntl();
  const pass = useMachinePass(eventId, true);
  const signIn = useSignThisMachineIn();
  const [phrase, setPhrase] = useState("");
  const now = useNow();

  if (pass.data) {
    const seconds = Math.round((new Date(pass.data.expires_at).getTime() - now) / 1000);
    return (
      <p className="flex items-center gap-1.5 border-t pt-3 text-xs text-muted-foreground">
        <KeyRound className="size-3.5" aria-hidden />
        <FormattedMessage
          defaultMessage="Signed in to {machine} as {handle} with the race's phrase, so this machine keeps copying without internet. It ends {when}."
          description="On a machine following a race: it holds a sign-in on the machine running it"
          values={{
            machine: pass.data.issued_by,
            handle: <span className="font-medium">{pass.data.handle}</span>,
            when: <FormattedRelativeTime value={seconds} numeric="auto" updateIntervalInSeconds={60} />,
          }}
        />
      </p>
    );
  }

  return (
    <form
      className="grid gap-1.5 border-t pt-3"
      onSubmit={(e) => {
        e.preventDefault();
        if (phrase.trim()) signIn.mutate({ eventId, passphrase: phrase }, { onSuccess: () => setPhrase("") });
      }}
    >
      <p className="text-xs text-muted-foreground">
        <FormattedMessage
          defaultMessage="Without internet this machine stops copying from {machine} within the hour, when its sign-in lapses. Sign it in with the race's phrase to keep it copying."
          description="On a machine following a race: why to sign it in with the race's phrase"
          values={{ machine }}
        />
      </p>
      <div className="flex flex-wrap gap-2">
        <Input
          className="max-w-xs"
          value={phrase}
          onChange={(e) => setPhrase(e.target.value)}
          autoComplete="off"
          aria-label={intl.formatMessage({
            defaultMessage: "The race's phrase",
            description: "Label of the field taking the race's phrase to sign this machine in",
          })}
          placeholder={intl.formatMessage({
            defaultMessage: "The race's phrase",
            description: "Label of the field taking the race's phrase to sign this machine in",
          })}
        />
        <Button type="submit" variant="outline" disabled={signIn.isPending || !phrase.trim()} loading={signIn.isPending}>
          <KeyRound className="size-4" aria-hidden />
          <FormattedMessage defaultMessage="Sign this machine in" description="Button signing this machine in to the machine running the race" />
        </Button>
      </div>
      {signIn.isError ? <RequestError error={signIn.error} /> : null}
    </form>
  );
}
