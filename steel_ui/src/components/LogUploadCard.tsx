import { useQuery, useQueryClient } from "@tanstack/react-query";
import { FormattedMessage, useIntl } from "react-intl";

import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Label } from "@/components/ui/label";
import { Switch } from "@/components/ui/switch";
import { can } from "@/lib/environment";

/** Mirrors `steel_app::log_upload::LogUploadState`. */
interface LogUploadState {
  enabled: boolean;
  last_upload_at?: string;
  last_error?: string;
}

async function invoke<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<T>(command, args);
}

/**
 * Whether this machine sends its log to the cloud's administrators (`steel_app::log_upload`) —
 * on unless switched off here — and when it last did.
 */
export function LogUploadCard() {
  const intl = useIntl();
  const queryClient = useQueryClient();
  const state = useQuery({
    queryKey: ["log-upload"],
    enabled: can.sendMachineLogs(),
    queryFn: () => invoke<LogUploadState>("log_upload_state"),
    refetchInterval: 60_000,
  });
  if (!can.sendMachineLogs() || !state.data) return null;
  const set = async (enabled: boolean) => {
    queryClient.setQueryData(["log-upload"], await invoke<LogUploadState>("log_upload_set", { enabled }));
  };
  return (
    <Card>
      <CardHeader>
        <CardTitle>
          <FormattedMessage id="logUpload.title" defaultMessage="Send this machine's log" description="Title of the log upload card" />
        </CardTitle>
        <CardDescription>
          <FormattedMessage
            id="logUpload.body"
            defaultMessage="Every few minutes while signed in, this machine sends its own log to the deployment's administrators, so a problem at a race can be looked into afterwards. Passwords and tokens are masked; it is kept for 30 days."
            description="What the log upload card does"
          />
        </CardDescription>
      </CardHeader>
      <CardContent className="grid gap-2 text-sm">
        <div className="flex items-center gap-3">
          <Switch id="log-upload" checked={state.data.enabled} onCheckedChange={(on) => void set(on)} />
          <Label htmlFor="log-upload">
            <FormattedMessage defaultMessage="Send the log" description="Switch of the log upload card" />
          </Label>
        </div>
        {state.data.enabled ? (
          <p className="text-xs text-muted-foreground">
            {state.data.last_error ? (
              state.data.last_error
            ) : state.data.last_upload_at ? (
              <FormattedMessage
                defaultMessage="Last sent {when}."
                description="Log upload card: when the log was last sent"
                values={{ when: intl.formatDate(new Date(state.data.last_upload_at), { timeStyle: "short", dateStyle: "short" }) }}
              />
            ) : (
              <FormattedMessage defaultMessage="Nothing sent yet." description="Log upload card: nothing sent so far" />
            )}
          </p>
        ) : null}
      </CardContent>
    </Card>
  );
}
