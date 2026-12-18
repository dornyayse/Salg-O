import { createFileRoute, Outlet } from "@tanstack/react-router";
import { KeyRoundIcon, PrinterIcon, UserIcon } from "lucide-react";
import { FormattedMessage, useIntl } from "react-intl";

import { useAuthUser } from "@/auth/useAuth";
import { SectionShell } from "@/components/SectionShell";
import type { SectionGroup } from "@/lib/sectionNav";

export const Route = createFileRoute("/profile")({
  component: ProfileLayout,
});

/**
 * The account, as a section of its own (`SectionShell`): which account this is and deleting it,
 * and the API keys that act as it — a page of their own, because a list of keys and the form
 * that makes one are a page's worth, and deleting the account should not be scrolled past on
 * the way to them.
 *
 * Keys live here rather than with the administrators because a key is a person's: it acts as
 * them and can never do more, so anybody may make their own. See docs/AI_ACCESS.md.
 */
const GROUPS: SectionGroup[] = [
  {
    key: "account",
    items: [
      {
        to: "/profile",
        end: true,
        icon: UserIcon,
        label: <FormattedMessage defaultMessage="Account" description="Profile nav: the account page" />,
      },
      {
        to: "/profile/printing",
        icon: PrinterIcon,
        label: <FormattedMessage defaultMessage="Printing" description="Profile nav: the printing page" />,
      },
      {
        to: "/profile/api-keys",
        icon: KeyRoundIcon,
        label: <FormattedMessage defaultMessage="API keys" description="Profile nav: the API keys page" />,
      },
    ],
  },
];

function ProfileLayout() {
  const intl = useIntl();
  const { user, loading } = useAuthUser();
  return (
    <SectionShell
      title={<FormattedMessage defaultMessage="Profile" description="Heading of the profile page" />}
      groups={GROUPS}
      navLabel={intl.formatMessage({
        defaultMessage: "Profile",
        description: "Accessible name of the profile pages' navigation",
      })}
    >
      {loading ? null : user ? (
        <Outlet />
      ) : (
        <p className="text-sm text-muted-foreground">
          <FormattedMessage defaultMessage="Nobody is signed in." description="Shown on the profile page with no account" />
        </p>
      )}
    </SectionShell>
  );
}
