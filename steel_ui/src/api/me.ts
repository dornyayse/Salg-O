import { useQuery } from "@tanstack/react-query";

import { type Backend, apis } from "./client";
import { can } from "@/lib/environment";

/** Path of the identity endpoint — mirrors `steel_event::ME_PATH`. */
export const ME_PATH = "/api/me";

/** Authenticated caller identity — mirrors `steel_event::UserInfo`. */
export interface UserInfo {
  uid: string;
  email: string | null;
  email_verified: boolean;
  name: string | null;
  /** Whether the server considers this caller a global administrator — on this request, so
   *  `false` while they act as a club (`docs/ACTING_AS.md`). */
  super_admin: boolean;
  /** Whether they may act as the administrator at all — what the account menu offers. */
  can_administer?: boolean;
}

/** Fetches the verified identity from a backend (sends the Bearer token via the
 *  client interceptor). */
export async function getMe(backend: Backend): Promise<UserInfo> {
  const { data } = await apis[backend].get<UserInfo>(ME_PATH);
  return data;
}

/**
 * TanStack Query hook for `/api/me`; only runs when `enabled` (i.e. signed in).
 *
 * # Why a machine's "no" is asked again and the cloud's is not
 *
 * On a deployment, `super_admin` is read from configuration and is the same answer for ever.
 * On a **machine** it is not: the machine has no administrator list of its own worth having,
 * so it asks the cloud about the caller and treats the answer as a grant
 * (`steel_event::remote_admin`). That lookup is a network round trip with a three-second
 * timeout on the path of the first page load, and when it cannot be made in time the honest
 * answer available is `false`.
 *
 * Which is fine for one request and wrong for the rest of the session: nothing refetches, so
 * a `false` that meant *"the cloud did not answer in time"* becomes *"you are not an
 * administrator"* until somebody presses refresh. That is what took the deployment switch
 * off one of two copies started together — one warmed its lookup in two milliseconds, the
 * other spent three hundred, and a slower moment would have taken it past the timeout.
 *
 * So a machine that says no is asked again, and only until it says yes. It costs one
 * loopback request a quarter-minute for somebody who genuinely is not an administrator, and
 * the machine answers those from its own cache without troubling the cloud.
 */
export function useMe(backend: Backend, enabled: boolean) {
  return useQuery({
    queryKey: ["me", backend],
    queryFn: () => getMe(backend),
    enabled,
    refetchInterval: (query) =>
      backend === "local" && query.state.data?.super_admin === false ? 15_000 : false,
  });
}

/**
 * The machine this page is talking to, when it will answer for itself.
 *
 * A venue machine mints an identity of its own on first run and accepts requests from its
 * own keyboard without a token — see `steel_event::local_operator`. This asks whether that
 * is the situation, and it asks by *trying*, which is the point: the alternative is the
 * `__STEEL_APP__` marker, and the marker is absent exactly when the desktop window is
 * loaded from the bundle rather than from the app's own server. Testing the capability
 * cannot be wrong about it the way testing a marker can.
 *
 * Answers null everywhere else, and cheaply: a browser on the venue's wifi is refused
 * because it is not loopback, and a browser on the cloud cannot reach 127.0.0.1:1421 at
 * all. Neither is retried — a machine either answers for itself or does not, and it will
 * not start doing so while somebody looks at the page.
 */
export function useLocalOperator() {
  return useQuery({
    queryKey: ["me", "local", "operator"],
    // Not asked at all from a web page, where it could only fail — and could hang behind
    // Chrome's local network prompt, holding every signed-in page. See the capability.
    enabled: can.askThisMachine(),
    queryFn: async () => {
      try {
        return await getMe("local");
      } catch {
        return null;
      }
    },
    retry: false,
    staleTime: 60 * 60 * 1000,
  });
}

/** Whether a uid belongs to a machine rather than a person — mirrors the Rust prefix. */
export function isMachine(uid: string | undefined | null): boolean {
  return Boolean(uid?.startsWith("machine:"));
}
