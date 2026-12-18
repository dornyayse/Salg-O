import { Link } from "@tanstack/react-router";
import { CheckIcon, CopyIcon, KeyRoundIcon } from "lucide-react";
import { type ReactNode, useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import type { CreatedApiKey } from "@/api/apiKeys";
import { NewKeyForm } from "@/components/ApiKeyCabinet";
import { Button } from "@/components/ui/button";
import { can, onAMachine } from "@/lib/environment";
import { cn } from "@/lib/utils";

/** What stands in for the key in every snippet until one is made here. */
const PLACEHOLDER = "YOUR_API_KEY";

type Client =
  | "claude-code"
  | "claude-web"
  | "claude-desktop"
  | "cursor"
  | "gemini-cli"
  | "chatgpt"
  | "script";

const CLIENTS: { id: Client; name: string }[] = [
  { id: "claude-code", name: "Claude Code" },
  { id: "claude-web", name: "claude.ai" },
  { id: "claude-desktop", name: "Claude Desktop" },
  { id: "cursor", name: "Cursor" },
  { id: "gemini-cli", name: "Gemini CLI" },
  { id: "chatgpt", name: "ChatGPT" },
  { id: "script", name: "Script" },
];

/**
 * The two that connect from their makers' servers rather than from the computer in front of
 * somebody: they reach a deployment on the internet and never a machine on a venue network.
 */
const FROM_THE_CLOUD = new Set<Client>(["claude-web", "chatgpt"]);

/** The text to paste for each client, against this server's own address; none for ChatGPT. */
function snippet(client: Client, origin: string, KEY: string): string | null {
  const mcp = `${origin}/api/mcp`;
  switch (client) {
    case "claude-code":
      return `claude mcp add --transport http steel ${mcp} --header "Authorization: Bearer ${KEY}"`;
    case "claude-desktop":
      // Through `mcp-remote`, which carries the header. The header goes in an environment
      // variable, as its own README advises, because a space inside an argument is split on
      // Windows.
      return JSON.stringify(
        {
          mcpServers: {
            steel: {
              command: "npx",
              args: ["-y", "mcp-remote", mcp, "--header", "Authorization:${AUTH_HEADER}"],
              env: { AUTH_HEADER: `Bearer ${KEY}` },
            },
          },
        },
        null,
        2,
      );
    case "cursor":
      return JSON.stringify(
        { mcpServers: { steel: { url: mcp, headers: { Authorization: `Bearer ${KEY}` } } } },
        null,
        2,
      );
    case "claude-web":
      // Typed into two fields of the connector form, not pasted as one block.
      return `URL: ${mcp}\nAuthorization: Bearer ${KEY}`;
    case "gemini-cli":
      return JSON.stringify(
        { mcpServers: { steel: { httpUrl: mcp, headers: { Authorization: `Bearer ${KEY}` } } } },
        null,
        2,
      );
    case "chatgpt":
      return null;
    case "script":
      return `curl -H "Authorization: Bearer ${KEY}" "${origin}/api/events?limit=5"`;
  }
}

/**
 * How to connect an assistant to steel, step by step: make a key here, paste the snippet for
 * the client in use — the new key already in it — and ask something. The snippets name this server, so a venue machine's dialog
 * points at the machine. `docs/AI_ACCESS.md`.
 */
export function AssistantSetup({ origin, event }: { origin: string; event: { id: string; name: string } }) {
  const intl = useIntl();
  const [client, setClient] = useState<Client>("claude-code");
  // The secret, once made: held by this dialog only, for the snippets, and gone with it.
  const [minted, setMinted] = useState<CreatedApiKey | null>(null);
  const text = snippet(client, origin, minted?.secret ?? PLACEHOLDER);

  return (
    <div className="grid gap-5 text-sm">
      <Step n={1}>
        {minted ? (
          <div className="grid gap-1 rounded-md border border-emerald-500/40 bg-emerald-500/10 px-3 py-2">
            <p className="flex items-center gap-2 font-medium">
              <CheckIcon className="size-4 text-emerald-600" aria-hidden />
              <FormattedMessage
                defaultMessage="Key “{name}” made, and put into the text below."
                description="AI setup dialog: a key was just made"
                values={{ name: minted.name }}
              />
            </p>
            <p className="text-muted-foreground">
              <FormattedMessage
                defaultMessage="It is shown only now: copy what you need before closing this. It can be revoked on your profile."
                description="AI setup dialog: the key is shown once"
              />
            </p>
          </div>
        ) : (
          <>
            <p>
              <FormattedMessage
                defaultMessage="Make a key for it. Give it the least it needs — “read only”, to ask questions — and keep it to this race."
                description="AI setup dialog, step 1"
              />
            </p>
            <NewKeyForm
              onMade={setMinted}
              event={event}
              defaultName={intl.formatMessage(
                { defaultMessage: "AI assistant · {race}", description: "Default name of a key made in the AI setup dialog" },
                { race: event.name },
              )}
            />
          </>
        )}
        {/* Beside the dialog rather than over the race. Not in the app's window or the APK,
            which refuse a new window; there it is an ordinary navigation. */}
        <Link
          to="/profile/api-keys"
          {...(can.openLinksInNewTabs() ? { target: "_blank", rel: "noreferrer" } : {})}
          className="inline-flex items-center gap-1.5 justify-self-start text-xs text-muted-foreground underline underline-offset-2"
        >
          <KeyRoundIcon className="size-3.5" aria-hidden />
          <FormattedMessage
            defaultMessage="Your keys, on your profile"
            description="AI setup dialog: link to the profile's API keys"
          />
        </Link>
      </Step>

      <Step n={2}>
        <p>
          {minted ? (
            <FormattedMessage defaultMessage="Add <app>Salg-O</app> to your assistant:" description="AI setup dialog, step 2, with a key made" />
          ) : (
            <FormattedMessage
              defaultMessage="Add <app>Salg-O</app> to your assistant, with your key in place of {key}:"
              description="AI setup dialog, step 2"
              values={{ key: <code className="font-mono text-xs">{PLACEHOLDER}</code> }}
            />
          )}
        </p>
        <div className="flex flex-wrap gap-1.5" role="tablist">
          {CLIENTS.map((c) => (
            <Button
              key={c.id}
              type="button"
              size="sm"
              role="tab"
              aria-selected={client === c.id}
              variant={client === c.id ? "default" : "outline"}
              onClick={() => setClient(c.id)}
            >
              {c.id === "script" ? (
                <FormattedMessage defaultMessage="Script" description="AI setup dialog: the tab for calling the API from a script" />
              ) : (
                c.name
              )}
            </Button>
          ))}
        </div>
        <p className="text-muted-foreground">
          <Where client={client} origin={origin} />
        </p>
        {FROM_THE_CLOUD.has(client) && onAMachine() ? (
          <p className="text-destructive">
            <FormattedMessage
              id="fy74lu" defaultMessage="It connects from the internet, so it cannot reach this machine on the venue network. Set it up from <app>Salg-O</app>'s website instead."
              description="AI setup dialog: a cloud assistant cannot reach a venue machine"
            />
          </p>
        ) : text ? (
          <Snippet text={text} />
        ) : null}
      </Step>

      <Step n={3}>
        <p>
          <FormattedMessage
            defaultMessage="Then ask it something, for example: “Who is still out in {race}?”"
            description="AI setup dialog, step 3"
            values={{ race: event.name }}
          />
        </p>
        <p className="text-muted-foreground">
          <FormattedMessage
            defaultMessage="It acts as you, never above the key's role. Every change it makes is one line in the race's history and can be undone there."
            description="AI setup dialog: what an assistant may do"
          />
        </p>
      </Step>
    </div>
  );
}

/** Where the snippet goes, for each client. */
function Where({ client, origin }: { client: Client; origin: string }) {
  const code = (text: string) => <code className="font-mono text-xs">{text}</code>;
  switch (client) {
    case "claude-code":
      return (
        <FormattedMessage defaultMessage="Run this in a terminal:" description="AI setup dialog: where the Claude Code command goes" />
      );
    case "claude-web":
      return (
        <FormattedMessage
          defaultMessage="Settings → Connectors → Add custom connector: the URL below, “No sign-in”, and the key under Request headers. Request headers are still being rolled out, so not every account has them yet; the Claude Desktop tab works for everyone."
          description="AI setup dialog: how to add steel as a custom connector on claude.ai"
        />
      );
    case "gemini-cli":
      return (
        <FormattedMessage
          defaultMessage="Add this to {file}. The Gemini app itself cannot connect to an MCP server of your own."
          description="AI setup dialog: where the Gemini CLI configuration goes"
          values={{ file: code("~/.gemini/settings.json") }}
        />
      );
    case "chatgpt":
      return (
        <FormattedMessage
          defaultMessage="Not yet. ChatGPT connects only to MCP servers that sign in with OAuth, and <app>Salg-O</app> signs in with an API key. Its custom GPT actions could use the OpenAPI document with a key, but OpenAI retires custom GPTs on 11 December 2026."
          description="AI setup dialog: why ChatGPT cannot be connected"
        />
      );
    case "claude-desktop":
      return (
        <FormattedMessage
          defaultMessage="Settings → Developer → Edit Config, add this to {file}, then restart Claude. Needs Node.js."
          description="AI setup dialog: where the Claude Desktop configuration goes"
          values={{ file: code("claude_desktop_config.json") }}
        />
      );
    case "cursor":
      return (
        <FormattedMessage
          defaultMessage="Add this to {file}:"
          description="AI setup dialog: where the Cursor configuration goes"
          values={{ file: code("~/.cursor/mcp.json") }}
        />
      );
    case "script":
      return (
        <FormattedMessage
          defaultMessage="Send the key with every request. The routes are described at {spec}."
          description="AI setup dialog: how a script uses the key"
          values={{ spec: code(`${origin}/api/openapi.json`) }}
        />
      );
  }
}

function Step({ n, children }: { n: number; children: ReactNode }) {
  return (
    <section className="grid grid-cols-[auto_1fr] gap-3">
      <span className="flex size-6 items-center justify-center rounded-full bg-muted text-xs font-semibold tabular-nums">
        {n}
      </span>
      <div className="grid min-w-0 gap-2">{children}</div>
    </section>
  );
}

/** A block to paste, with a copy button. */
function Snippet({ text }: { text: string }) {
  const intl = useIntl();
  const [copied, setCopied] = useState(false);
  const copy = async () => {
    try {
      // Only in a secure context — not on a venue machine's plain-HTTP address, where the text
      // stays on screen to be selected.
      await navigator.clipboard?.writeText(text);
      setCopied(true);
      setTimeout(() => setCopied(false), 2000);
    } catch {
      setCopied(false);
    }
  };
  return (
    <div className="relative min-w-0">
      <pre className="overflow-x-auto rounded-md border bg-muted/50 px-3 py-2 pr-10 font-mono text-xs whitespace-pre-wrap [overflow-wrap:anywhere]">
        {text}
      </pre>
      <Button
        type="button"
        size="icon"
        variant="ghost"
        className={cn("absolute top-1 right-1 size-7")}
        onClick={copy}
        aria-label={intl.formatMessage({ defaultMessage: "Copy", description: "Copies a setup snippet" })}
      >
        {copied ? <CheckIcon className="size-4" aria-hidden /> : <CopyIcon className="size-4" aria-hidden />}
      </Button>
    </div>
  );
}
