import { DatabaseIcon, RouteIcon } from "lucide-react";
import { lazy, Suspense, useState } from "react";
import { useIntl } from "react-intl";

import { useAuthUser } from "@/auth/useAuth";
import { useMe } from "@/api/me";
import { can } from "@/lib/environment";
import type { DevtoolsTab } from "@/components/DevtoolsPanels";

const DevtoolsPanels = lazy(() => import("@/components/DevtoolsPanels"));

/**
 * Our own split button for TanStack's devtools, at the foot of the page on the left, in place
 * of the libraries' floating logos: the left half opens the Router's, the right half the Query's. Offered in a development build and to the
 * deployment's administrators — nobody else is shown it, and the panels are a chunk of their
 * own, fetched on the first press.
 *
 * **Hidden until asked for**, on this device: `?devtools=1` in any address turns it on and
 * `?devtools=0` off again (`steel.devtools` in local storage). It sat over the foot of every
 * list, on the screens it was least wanted on.
 */
const WANTED_KEY = "steel.devtools";

/** Whether this device asked for the button; the address may say so, and is remembered. */
function wanted(): boolean {
  try {
    const asked = new URLSearchParams(window.location.search).get("devtools");
    if (asked === "1") window.localStorage.setItem(WANTED_KEY, "1");
    if (asked === "0") window.localStorage.removeItem(WANTED_KEY);
    return window.localStorage.getItem(WANTED_KEY) === "1";
  } catch {
    return false;
  }
}

export function DevtoolsButton() {
  const intl = useIntl();
  const { user } = useAuthUser();
  const me = useMe("online", Boolean(user));
  const [open, setOpen] = useState(false);
  const [tab, setTab] = useState<DevtoolsTab>("router");
  const [loaded, setLoaded] = useState(false);
  const [shown] = useState(wanted);
  if (!shown) return null;
  if (!import.meta.env.DEV && !(me.data?.super_admin && can.administerTheDeployment())) return null;
  return (
    <>
      {open ? null : (
        <div className="fixed bottom-3 left-3 z-[60] flex overflow-hidden rounded-full border bg-background text-muted-foreground shadow-md">
          {(
            [
              ["router", RouteIcon, intl.formatMessage({ defaultMessage: "Router devtools", description: "Left half of the devtools button: opens TanStack Router's devtools" })],
              ["query", DatabaseIcon, intl.formatMessage({ defaultMessage: "Query devtools", description: "Right half of the devtools button: opens TanStack Query's devtools" })],
            ] as const
          ).map(([which, Icon, label], i) => (
            <button
              key={which}
              type="button"
              className={`flex h-9 w-10 cursor-pointer items-center justify-center hover:bg-muted hover:text-foreground ${i === 0 ? "border-r" : ""}`}
              aria-label={label}
              title={label}
              onClick={() => {
                setTab(which);
                setLoaded(true);
                setOpen(true);
              }}
            >
              <Icon className="size-4" aria-hidden />
            </button>
          ))}
        </div>
      )}
      {/* Kept mounted once loaded, hidden when closed, so the panels keep their state. */}
      {loaded ? (
        <div hidden={!open}>
          <Suspense fallback={null}>
            <DevtoolsPanels tab={tab} onTab={setTab} onClose={() => setOpen(false)} />
          </Suspense>
        </div>
      ) : null}
    </>
  );
}
