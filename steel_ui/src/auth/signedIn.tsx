import { useEffect, type ReactNode } from "react";
import { useNavigate } from "@tanstack/react-router";

import { isMachine, useLocalOperator } from "@/api/me";
import { heldVenueSession } from "@/api/venue";
import { useAuthUser } from "@/auth/useAuth";
import { DelayedFallback } from "@/components/DelayedFallback";

/**
 * Whether this page may ask for per-user data, and whether that is still being worked out.
 *
 * Three kinds of signed in, not one: an account, a helper holding the race's shared phrase
 * (no account, never will have), and a machine answering for its own keyboard (no account,
 * no internet to make one). Nothing is decided while the machine is still being asked, or a
 * page that would have been allowed flashes a redirect on its way to being allowed.
 */
export function useSignedIn(): { signedIn: boolean; deciding: boolean } {
  const { user, loading } = useAuthUser();
  const venue = heldVenueSession();
  const machine = useLocalOperator();
  const signedIn = Boolean(user || venue) || isMachine(machine.data?.uid);
  return { signedIn, deciding: !venue && (loading || machine.isLoading) };
}

/**
 * Renders its children only for somebody signed in; anybody else is sent to sign in and
 * brought **back here** afterwards (`?next=`, checked by `somewhereHere`), because the
 * page they were sent a link to is the one they wanted, not the events list.
 */
export function SignedInOnly({ children }: { children: ReactNode }) {
  const navigate = useNavigate();
  const { signedIn, deciding } = useSignedIn();

  useEffect(() => {
    if (!deciding && !signedIn) {
      const here = window.location.pathname + window.location.search + window.location.hash;
      void navigate({ to: "/login", search: { next: here }, replace: true });
    }
  }, [signedIn, deciding, navigate]);

  if (!signedIn) return <DelayedFallback className="page-width py-16" />;
  return <>{children}</>;
}
