import type * as React from "react";
import { CheckIcon } from "lucide-react";
import { useState } from "react";
import { Link } from "@tanstack/react-router";
import type { User } from "firebase/auth";
import { FormattedMessage, useIntl } from "react-intl";

import { useActingOrg, useChooseActingOrg } from "@/api/acting";
import { ADMINISTRATOR } from "@/lib/actingOrg";
import { fullName, useAvatarUrl, useMyAvatarVersion, useMyDetails } from "@/api/person";
import { useConfirm } from "@/components/Confirm";
import { OrgRoleName } from "@/components/orgs";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/menu";
import { cn } from "@/lib/utils";

/**
 * Who is signed in, and the two things anybody does about it.
 *
 * The bar used to carry a "Sign out" button, which is a strange thing to give permanent
 * space to: it is the one action nobody comes to the page intending to take, and it sat
 * where a person's own identity should be. On a 390px bar it was also a word competing with
 * the race's name for room.
 *
 * So the bar shows *who you are* and the actions live behind it. That is the arrangement
 * everybody already knows from every other application, which is the point — a round picture
 * at the end of a bar needs no label to be understood.
 *
 * # Why the email is shown and not just the name
 *
 * Because it is the thing that is unique. A club laptop is signed in as somebody, and the
 * question somebody actually has in front of it is "is this *my* account or the one it was
 * set up with" — two people called Gábor answer that with an address and not with a
 * display name.
 */
export function AccountMenu({
  user,
  onSignOut,
  onNavigate,
  children,
  named = false,
}: {
  user: User;
  onSignOut: () => void;
  onNavigate?: () => void;
  /** What this person is *here* — their role on the open event — under who they are. */
  children?: React.ReactNode;
  /** Name and organisation beside the picture on a phone too — where the bar has the room. */
  named?: boolean;
}) {
  const intl = useIntl();
  // Who they are and which club they act as (`docs/ACTING_AS.md`), both on the button: the
  // club decides what they may do, so it is never further away than their own name.
  const details = useMyDetails();
  const avatarVersion = useMyAvatarVersion();
  const { org, role, orgs, administrator, canAdminister } = useActingOrg(true);
  const choices = orgs.length + (canAdminister ? 1 : 0);
  const chooseNow = useChooseActingOrg();
  const confirm = useConfirm();
  // Asked first: what can be seen and done follows the choice, and every open page reloads.
  const choose = {
    isPending: chooseNow.isPending,
    mutate: async (orgId: string, label: string) => {
      const ok = await confirm({
        title: intl.formatMessage(
          { defaultMessage: "Act as {name}?", description: "Title of the confirmation before switching organisation" },
          { name: label },
        ),
        description:
          orgId === ADMINISTRATOR
            ? intl.formatMessage({
                defaultMessage:
                  "As the administrator you can see and change every race and organisation, and what you do from now on is recorded as done by the administrator. Open pages reload.",
                description: "Body of the confirmation before acting as the deployment's administrator",
              })
            : intl.formatMessage({
                defaultMessage:
                  "What you can see and change follows the organisation you act as, and what you do from now on is recorded as done in its name. Open pages reload.",
                description: "Body of the confirmation before switching organisation",
              }),
        confirmLabel: intl.formatMessage({ defaultMessage: "Switch", description: "Confirms switching organisation" }),
      });
      if (ok) chooseNow.mutate({ orgId, label });
    },
  };
  const name = fullName(details.data) ?? user.displayName ?? user.email ?? user.uid;
  const handle = details.data?.tag ? `${details.data.nickname}#${details.data.tag}` : null;

  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button
          type="button"
          variant="ghost"
          className={cn(
            "h-10 max-w-64 gap-2 rounded-lg px-1 pr-2 sm:pr-2.5",
            named ? "max-w-[12rem] sm:max-w-64" : "max-w-[9rem] sm:max-w-64",
          )}
          aria-label={intl.formatMessage(
            {
              defaultMessage: "Signed in as {who} — account menu",
              description: "Label of the avatar button that opens the account menu",
            },
            { who: signedInAs(user) },
          )}
        >
          <Avatar user={user} version={avatarVersion.data ?? null} />
          {/* Who, and as which organisation, at every width. On a phone the bar has room only for
              the short name, so the role waits for a wider screen (and the menu). */}
          <span className="grid min-w-0 text-left leading-tight">
            <span className="truncate text-sm font-medium">{name}</span>
            <span className="truncate text-xs font-normal text-muted-foreground" title={org?.name}>
              {administrator ? (
                <FormattedMessage
                  defaultMessage="Administrator"
                  description="Account button: the person acts as the deployment's administrator"
                />
              ) : org ? (
                <>
                  {org.short_name || org.name}
                  {role ? (
                    <span className={named ? undefined : "hidden sm:inline"}>
                      {" · "}
                      <OrgRoleName role={role} />
                    </span>
                  ) : null}
                </>
              ) : (
                <FormattedMessage defaultMessage="No organisation" description="Account button: the person acts as no organisation" />
              )}
            </span>
          </span>
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="min-w-64">
        {/* Not an item: it is not something to press, and making it focusable would put a
            dead stop between the button and the first real action for anybody arriving by
            keyboard. */}
        <div className="px-2 py-1.5">
          <p className="truncate text-sm font-medium">{name}</p>
          {handle ? <p className="truncate text-xs text-muted-foreground">{handle}</p> : null}
          {user.email && user.email !== name ? <p className="truncate text-xs text-muted-foreground">{user.email}</p> : null}
          {children ? <div className="mt-1.5">{children}</div> : null}
        </div>
        <DropdownMenuSeparator />
        {/* Which club to act as: the one shown, or another of theirs. */}
        <p className="px-2 pt-1 pb-0.5 text-xs font-medium text-muted-foreground">
          <FormattedMessage defaultMessage="Acting as" description="Account menu: heading over the organisation the person acts as" />
        </p>
        {canAdminister ? (
          <DropdownMenuItem
            disabled={choices === 1 || choose.isPending}
            onSelect={() => {
              if (!administrator) {
                void choose.mutate(
                  ADMINISTRATOR,
                  intl.formatMessage({
                    defaultMessage: "Administrator",
                    description: "Account button: the person acts as the deployment's administrator",
                  }),
                );
              }
            }}
          >
            <CheckIcon className={cn("size-4", administrator ? "opacity-100" : "opacity-0")} aria-hidden />
            <span className="min-w-0 flex-1 truncate">
              <FormattedMessage
                defaultMessage="Administrator"
                description="Account menu: act as the deployment's administrator rather than a club"
              />
            </span>
            <span className="text-xs text-muted-foreground">
              <FormattedMessage defaultMessage="whole site" description="Account menu: what the administrator choice covers" />
            </span>
          </DropdownMenuItem>
        ) : null}
        {orgs.length === 0 ? (
          <DropdownMenuItem asChild>
            <Link to="/organisations" onClick={onNavigate}>
              <FormattedMessage
                defaultMessage="Create or join an organisation"
                description="Account menu: the person belongs to no organisation"
              />
            </Link>
          </DropdownMenuItem>
        ) : (
          orgs.map((o) => (
            <DropdownMenuItem
              key={o.id}
              disabled={choices === 1 || choose.isPending}
              onSelect={() => {
                if (o.id !== org?.id || administrator) void choose.mutate(o.id, o.short_name ? `${o.name} (${o.short_name})` : o.name);
              }}
            >
              <CheckIcon className={cn("size-4", o.id === org?.id && !administrator ? "opacity-100" : "opacity-0")} aria-hidden />
              <span className="min-w-0 flex-1 truncate">{o.name}</span>
              {o.short_name ? <span className="font-mono text-xs text-muted-foreground">{o.short_name}</span> : null}
              <span className="text-xs text-muted-foreground">
                <OrgRoleName role={o.role} />
              </span>
            </DropdownMenuItem>
          ))
        )}
        <DropdownMenuSeparator />
        <DropdownMenuItem asChild>
          <Link to="/profile" onClick={onNavigate}>
            <FormattedMessage
              defaultMessage="Profile"
              description="Account menu link to the profile page"
            />
          </Link>
        </DropdownMenuItem>
        <DropdownMenuSeparator />
        <DropdownMenuItem
          onSelect={() => {
            onNavigate?.();
            onSignOut();
          }}
        >
          <FormattedMessage defaultMessage="Sign out" description="Sign-out button" />
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

/**
 * A person's picture: their own, else their Gravatar (both through the deployment's
 * `/api/avatars`), else the provider's, else initials.
 */
export function Avatar({ user, version, className }: { user: User; version?: string | null; className?: string }) {
  const shared = cn("size-8 shrink-0 rounded-full object-cover", className);
  const ours = useAvatarUrl(user.uid, version);
  const [failed, setFailed] = useState<string[]>([]);
  const src = [ours, user.photoURL].find((url): url is string => Boolean(url) && !failed.includes(url!));
  if (src) {
    return (
      <img
        src={src}
        alt=""
        className={shared}
        referrerPolicy="no-referrer"
        onError={() => setFailed((was) => [...was, src])}
      />
    );
  }
  return (
    <span
      aria-hidden
      className={cn(
        shared,
        "flex items-center justify-center bg-primary/10 text-xs font-semibold text-primary",
      )}
    >
      {initials(user)}
    </span>
  );
}

function signedInAs(user: User): string {
  return user.displayName || user.email || "this account";
}

/**
 * One or two letters from whatever the account has.
 *
 * A display name gives its first two words' initials; an address gives the first letter of
 * the part before the `@`, which is the only thing there that is about a person. Anything
 * else falls back to a shape rather than an empty circle.
 */
function initials(user: User): string {
  const name = user.displayName?.trim();
  if (name) {
    const parts = name.split(/\s+/).filter(Boolean);
    const letters = parts.slice(0, 2).map((part) => [...part][0] ?? "");
    if (letters.length) return letters.join("").toUpperCase();
  }
  const email = user.email?.trim();
  if (email) {
    const first = [...email.split("@")[0]].find((ch) => /\p{L}|\p{N}/u.test(ch));
    if (first) return first.toUpperCase();
  }
  return "·";
}
