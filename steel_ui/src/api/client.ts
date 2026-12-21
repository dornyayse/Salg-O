import { noteUpdateRequired } from "@/lib/updateRequired";
import { EVENT_PASSWORD_HEADER, eventPasswordFor } from "@/lib/eventPassword";
import axios, {
  AxiosError,
  type AxiosInstance,
  type AxiosResponse,
  type InternalAxiosRequestConfig,
} from "axios";
import { onAuthStateChanged, type User } from "firebase/auth";

import { getFirebaseAuth } from "@/firebase";
import { can, onAMachine } from "@/lib/environment";
import { journal, journalClient, rememberRoute } from "@/lib/journal";
import { deviceCode } from "@/lib/deviceCode";
import { measureRequest, requestEnded, requestStarted } from "@/lib/perf";
import { actingOrg } from "@/lib/actingOrg";
import { throttleRequest, throttleResponse } from "@/lib/throttle";

// The UI can talk to two Rust servers:
//   - `online` → the deployment serving this page
//   - `local`  → steel_app's embedded server on the machine at the finish (loopback:1421)
// Both expose the identical steel_event API.
export type Backend = "local" | "online";

// An empty base makes requests relative, so they go to whatever host is serving the
// page: `/api/me` on steel.example.com, and on a LAN address, and on the desktop app —
// with no build-time knowledge of any of them. Baking in an absolute URL is what broke
// access through a proxied hostname, and it would be mixed content under HTTPS too.
//
// This assumes whatever serves the frontend also routes `/api` to steel_online: the dev
// server proxies it (see vite.config.ts), steel_app serves both itself, and a reverse
// proxy in front of a deployment should do the same. Where the API genuinely lives on
// another origin, VITE_ONLINE_API_BASE_URL still overrides this — the compose setup does
// exactly that, since its two containers are separate origins.
const SAME_ORIGIN = "";

/**
 * What a steel_app injects into the page it serves. Absent everywhere else.
 *
 * The same bundle is served by the cloud and by every app, and from here they look
 * identical — so the app says which it is, in the page itself, before any module runs.
 */
export interface AppMarker {
  /** The origin this page came from. */
  origin: string;
  /** Where the machine can be reached from other devices, when it knows. */
  lan: string;
}

/** The marker, when this page was served by a steel_app. */
export function servedByApp(): AppMarker | null {
  if (typeof window === "undefined") return null;
  const marker = (window as unknown as { __STEEL_APP__?: AppMarker }).__STEEL_APP__;
  return marker && typeof marker.origin === "string" ? marker : null;
}

/**
 * Where an event lives, and therefore which server answers for it. Inside steel_app there are
 * two servers, and asking whichever one served the page is wrong for a race that only exists in
 * the cloud: the edit lands in the machine's copy, and whether it ever arrives becomes a
 * question about the sync loop rather than about the thing somebody just pressed.
 *
 * - **local** — made on this machine with "keep it on this machine" ticked, and never sent
 *   anywhere. `local_only` on the event document is the durable form of this, decided at
 *   creation and not changeable afterwards, which is what makes it safe to remember here
 *   for the life of the page.
 * - **cloud** — the deployment's, and nothing here is running it. Every request about it
 *   goes to the deployment.
 * - **cloud_local_master** — the cloud's event, being run by *this* machine. It is the
 *   cloud's race and it is answered here: this machine holds the lease, so it is the single
 *   writer, and the deployment refuses race-day writes to it from anywhere else
 *   (`master_http::require_writable`) while pushing the machine's state up so the cloud copy
 *   stays worth reading. So the screens talk to the machine, which is both the fast path and
 *   the one that keeps working when the venue's uplink does not.
 *
 * `local` never changes, so it is remembered for the life of the page. Which of the other two
 * applies **does** change, the moment a lease is taken or given back — remembered briefly and
 * thrown away by [`forgetEventMastership`] on a claim or release.
 */
export type EventPlacement = "cloud" | "local" | "cloud_local_master";

/** Whether a placement means "this machine answers for it". */
export function answeredHere(placement: EventPlacement): boolean {
  return placement !== "cloud";
}

/** The port this copy of the app serves on, injected by the window that opened this page. */
function appPort(): number {
  const port = (globalThis as { __STEEL_PORT__?: unknown }).__STEEL_PORT__;
  return typeof port === "number" && port > 0 ? port : 1421;
}

export const API_BASE_URLS: Record<Backend, string> = {
  // `local` means "the machine running the event". Which host that is depends on who
  // served this page:
  //
  //   - a browser on somebody's own machine, pointed at the cloud → loopback, because the
  //     steel_app being asked about is the one on that same desk;
  //   - a browser pointed at a steel_app over the network → **this origin**, because the
  //     app that served the page *is* the machine in question. Asking loopback there
  //     would ask the phone in somebody's pocket, which is running nothing at all.
  local:
    import.meta.env.VITE_LOCAL_API_BASE_URL ??
    servedByApp()?.origin ??
    // The window before it has moved onto its own server, which is the only time the
    // marker is missing inside the app. The port comes from the window that opened this
    // page rather than from a constant, because a machine may be running several copies
    // and 1421 is whichever of them started first — see `auth/appOrigin`.
    `http://127.0.0.1:${appPort()}`,
  // **A page a machine served asks that machine**, like the desktop window does, even where
  // the build carries a cloud address. The APK's build does (`build-android.yml`), for the one
  // moment before its page is on its own server; past that moment a baked address is the
  // cloud the phone was *built* for, not the one it was switched to, and a switch to the test
  // deployment changed the phone's sync and nothing on its screens.
  online: servedByApp() ? SAME_ORIGIN : (import.meta.env.VITE_ONLINE_API_BASE_URL ?? SAME_ORIGIN),
};

/**
 * Resolves once Firebase has decided whether anybody is signed in.
 *
 * Firebase restores the session from IndexedDB asynchronously and reports the outcome —
 * a user, or nobody — through the first `onAuthStateChanged`. Before that fires,
 * `currentUser` is null and indistinguishable from signed out, which is how a signed-in
 * person's first request went out bare.
 *
 * Computed once and shared: after the first request this is a settled promise, so nothing
 * below waits again. The timeout is there because every request is behind this — if the
 * auth SDK never reports (offline, blocked, misconfigured), requests should go out
 * unauthenticated and be refused honestly rather than hang forever with no error to show.
 */
let authSettled: Promise<void> | null = null;
function authRestored(): Promise<void> {
  const auth = getFirebaseAuth();
  if (!auth) return Promise.resolve();
  if (!authSettled) {
    authSettled = new Promise<void>((resolve) => {
      const done = () => {
        clearTimeout(timer);
        stop();
        resolve();
      };
      const timer = setTimeout(done, AUTH_RESTORE_TIMEOUT_MS);
      const stop = onAuthStateChanged(auth, done, done);
    });
  }
  return authSettled;
}

/** How long a request waits for the session to be restored before going out bare. */
const AUTH_RESTORE_TIMEOUT_MS = 5000;

/**
 * The bearer this browser would send, or nothing: the Firebase ID token, or a venue session
 * where there is no account. A real account always wins — somebody properly signed in acts as
 * themselves even on a machine where a phrase was typed earlier. Under SSR there is no auth
 * instance and the request goes out bare, which is correct: SSR renders the signed-out view.
 *
 * Split out of [`attachToken`] because axios is not the only sender — an SSE stream is read
 * with `fetch` and needs the same answer by the same rules. (`EventSource` cannot set a header
 * and would put the token in the URL, where every access log between here and the machine
 * would keep it.)
 */
/**
 * The account's ID token — or, when it has lapsed and cannot be renewed for want of a signal,
 * the next best thing on a page a machine served: the race's phrase session if one was signed
 * into since (a helper on the venue's wifi, whose account the machine cannot take), else the
 * lapsed token itself, which the machine takes from its own keyboard for a while past expiry
 * (`steel_event::auth::OFFLINE_GRACE`) so the finish laptop's operator is not signed out of
 * their own race an hour into a forest. Everywhere else a lapsed account is refused.
 */
/**
 * How long a machine's page waits for Firebase to refresh a token before it uses the one it
 * holds. A refresh needs Google; a network that is *there and not answering* — a VPN routing
 * nowhere, a hotel's sign-in wall — neither answers nor fails, and every request this page
 * makes is behind this token, the machine's own included: the app showed a spinner for ever
 * on a race held on its own disk.
 */
const TOKEN_WAIT_MS = 4_000;
/** After a refresh that did not come back, how long the held token is used without asking again. */
const TOKEN_BACKOFF_MS = 30_000;
let tokenSlowUntil = 0;

function refreshed(user: User): Promise<string> {
  if (!onAMachine()) return user.getIdToken();
  if (Date.now() < tokenSlowUntil) return Promise.reject(new Error("the sign-in service is not answering"));
  return new Promise<string>((resolve, reject) => {
    const timer = setTimeout(() => {
      tokenSlowUntil = Date.now() + TOKEN_BACKOFF_MS;
      reject(new Error("the sign-in service is not answering"));
    }, TOKEN_WAIT_MS);
    user.getIdToken().then(
      (token) => {
        clearTimeout(timer);
        tokenSlowUntil = 0;
        resolve(token);
      },
      (error: unknown) => {
        clearTimeout(timer);
        reject(error instanceof Error ? error : new Error(String(error)));
      },
    );
  });
}

export async function accountToken(user: User): Promise<string> {
  try {
    return await refreshed(user);
  } catch (error) {
    if (!onAMachine()) throw error;
    const venue = heldVenueToken();
    if (venue) return venue;
    const held = (user.toJSON() as { stsTokenManager?: { accessToken?: string } }).stsTokenManager?.accessToken;
    if (held) return held;
    throw error;
  }
}

export async function bearerToken(): Promise<string | null> {
  let user = getFirebaseAuth()?.currentUser;
  if (!user) {
    await authRestored();
    user = getFirebaseAuth()?.currentUser;
  }
  if (user) return await accountToken(user);
  return heldVenueToken();
}

async function attachToken(config: InternalAxiosRequestConfig) {
  let user = getFirebaseAuth()?.currentUser;
  // `currentUser` is null until Firebase has read the session back out of IndexedDB, so a
  // route fetching during hydration — every event page, via the router's optimistic loader —
  // would otherwise send its first request bare and be answered 401 while signed in. The
  // promise has already resolved for every request after the first.
  if (!user) {
    await authRestored();
    user = getFirebaseAuth()?.currentUser;
  }
  if (user) {
    config.headers.set("Authorization", `Bearer ${await accountToken(user)}`);
    return config;
  }
  const venue = heldVenueToken();
  if (venue) {
    config.headers.set("Authorization", `Bearer ${venue}`);
  }
  return config;
}

/**
 * The venue token this browser holds, read from storage on every request: signing in or out has
 * to take effect without rebuilding these clients, and the token outlives any React tree.
 * Duplicated rather than imported from `./venue`, which imports this module — a cycle through
 * the axios instances is worse than four lines.
 */
function heldVenueToken(): string | null {
  if (typeof window === "undefined") return null;
  try {
    const raw = window.localStorage?.getItem("steel-venue-session");
    if (!raw) return null;
    const held = JSON.parse(raw);
    if (!held?.token || Date.parse(held.expires_at) < Date.now()) return null;
    return held.token as string;
  } catch {
    return null;
  }
}

/**
 * Refuses a reply that is the application's own HTML rather than an answer.
 *
 * Every way this frontend is served resolves an unknown path to `index.html` — a SPA
 * needs that for its own routes, and the desktop and Android apps do it for everything in
 * their bundle. So an API call that reaches a server with no API does not fail: it comes
 * back **200 with the page in it**.
 *
 * One check here rather than a guard per call site: the failure is a property of how the page
 * is served, so it can arrive on any route, and a list that quietly becomes a nine-thousand
 * character string is not a shape each caller should defend against separately. See
 * `docs/HISTORY.md` for what it looked like on a phone.
 */
function refuseTheShell(response: AxiosResponse): AxiosResponse {
  const type = String(response.headers?.["content-type"] ?? "");
  if (type.includes("json")) return response;
  // A 204 and a file download are both legitimately not JSON. Only *HTML* where an answer
  // was expected is the shell coming back.
  if (!type.includes("html")) return response;
  throw new AxiosError(
    `the server answered ${response.config?.url ?? "that request"} with the application ` +
      "page rather than an answer — there is no API at this address",
    "ERR_SHELL_INSTEAD_OF_API",
    response.config,
    response.request,
    response,
  );
}

/**
 * Where the cloud is, from here.
 *
 * It lives beside the other two addresses rather than with the feature that first needed
 * it, because it is the same kind of fact and three modules now depend on it: pairing (the
 * key that mints sessions is on one server), the app's merged event list, and the routing
 * below. `api/pairing` re-exports it, so its callers are unchanged.
 *
 * Asked for rather than assumed. A relative request from the Android app goes to its own
 * bundle and one from a venue browser goes to the venue machine, so both have to be told:
 * `/api/version` on whatever machine this page is talking to reports the cloud it syncs
 * with, which makes the address configuration on that machine (`STEEL_CLOUD_URL`) instead
 * of a constant baked into an APK. A deployment that overrides the API base has already
 * said where the cloud is, and that wins.
 *
 * `""` is the answer on a deployment, where relative is correct — and also the answer when
 * a machine has no cloud at all, which is why callers that must not fall back to this
 * machine check for it rather than concatenating blindly.
 *
 * Remembered, because a page load asks repeatedly and the answer is a property of the
 * machine. "Once" stopped being "for ever" when steel_app gained the ability to be pointed
 * at a different deployment while running (`api/cloudChoice`), which calls
 * [`forgetCloudBase`].
 */
let discoveredCloud: string | null | undefined;

/** Forgets the remembered address, so the next caller asks the machine again. */
export function forgetCloudBase() {
  discoveredCloud = undefined;
  // Everything known about where events are answered was worked out against the deployment
  // being left behind: its races are not this one's, and no lease here survives the move.
  localOnlyEvents.clear();
  askingLocalOnly.clear();
  forgetEventMastership();
}

export async function cloudBase(): Promise<string> {
  if (discoveredCloud !== undefined) return discoveredCloud ?? "";
  const configured = import.meta.env.VITE_ONLINE_API_BASE_URL;
  // A build's address is the answer only where no machine served the page. On a machine it
  // is what the machine was built for, and the machine's own answer — which follows the
  // deployment chosen on it — comes first; the baked one is left for a machine that does
  // not answer.
  if (configured && !servedByApp()) {
    discoveredCloud = String(configured).replace(/\/+$/, "");
    return discoveredCloud;
  }
  let answered = false;
  try {
    if (!can.askThisMachine()) throw new Error("no machine behind a web page");
    const { data } = await apis.local.get<{ cloud?: string }>("/api/version");
    answered = true;
    if (data?.cloud) {
      discoveredCloud = data.cloud.replace(/\/+$/, "");
      return discoveredCloud;
    }
  } catch {
    // No machine to ask, or it did not answer. Falls through to this origin, which is the
    // right answer on the cloud itself and a harmless wrong one anywhere else — the
    // request fails and the screen says so.
  }
  // A machine that answered "no cloud" — switched off the network — has none, whatever
  // it was built for.
  if (configured && !answered) {
    discoveredCloud = String(configured).replace(/\/+$/, "");
    return discoveredCloud;
  }
  discoveredCloud = null;
  return "";
}

/**
 * The half that never changes: whether the event was made to stay on this machine.
 *
 * Safe to remember for the life of the page because the fact behind it does not change.
 * `local_only` is decided when the event is created and refused afterwards, precisely so
 * that nothing has to reconcile an event that changed its mind about where it lives.
 */
const localOnlyEvents = new Map<string, boolean>();
const askingLocalOnly = new Map<string, Promise<boolean>>();

/**
 * The half that does: whether this machine is currently running the race.
 *
 * Kept for [`MASTERSHIP_GOOD_FOR`] rather than for the life of the page, because a lease is
 * taken and given back while somebody is looking at the screen — and getting this wrong in
 * either direction sends writes to a server that will refuse them. The window is short
 * enough that a claim made on another machine is followed within one, and long enough that
 * it costs one request every twenty seconds rather than one per call.
 *
 * **Only [`mastersHere`] writes it**, and that is not tidiness. The event pages poll
 * `/master` anyway, and feeding *that* answer in here looked like free freshness — but the
 * poll is routed by this very cache, so for an unmastered race it asked the deployment,
 * which answers `is_master: false` whoever holds the claim, and wrote that straight back.
 * The loop pinned every such race to `cloud` for ever: a machine took a race and could then
 * not write to it, because its own writes went to a deployment that refuses them while a
 * machine holds the lease. One writer, asking the one server that can answer "is it me".
 */
const masteredHere = new Map<string, { here: boolean; at: number }>();
const askingMastership = new Map<string, Promise<boolean>>();
const MASTERSHIP_GOOD_FOR = 20_000;

/**
 * Record where an event lives, from a document that has just been read.
 *
 * Called by the hooks that fetch events, so the ordinary path never costs the extra
 * request below: by the time a screen asks for anything *about* an event, the list or the
 * event itself has usually already said which kind it is.
 */
export function rememberEventPlacement(id: string, localOnly: boolean | undefined): void {
  // A server that did not say is not evidence of either answer.
  if (typeof localOnly !== "boolean") return;
  localOnlyEvents.set(id, localOnly);
}

// There is deliberately no `rememberEventMastership`. One existed, so that a screen already
// polling `/master` could feed the answer in for free, and it is what caused the bug this
// cache's header describes: the poll is routed *by* this cache, so it asked the wrong server
// and wrote the wrong answer back. A setter anybody can call is an invitation to do that
// again from somewhere new. `mastersHere` asks the machine, and nothing else writes here.

/**
 * Forget who is running the race, so the next request asks again.
 *
 * Called the moment a claim is taken or given back. Waiting for the window above to lapse
 * would leave the first writes after a claim going to the server that has just stopped
 * being the right one — which is the one moment somebody is certain to be typing.
 */
export function forgetEventMastership(id?: string): void {
  if (id) {
    masteredHere.delete(id);
    askingMastership.delete(id);
    return;
  }
  masteredHere.clear();
  askingMastership.clear();
}

/**
 * Whether the event was made to stay here, asking the machine if nobody has said yet.
 *
 * The machine is asked rather than the cloud because it is the one that can answer for both
 * kinds: it holds its own events *and* a copy of every cloud event joined onto it, and
 * `local_only` on that copy is the answer. A 404 is an answer too — an event this machine
 * has never held cannot be one of its local-only ones.
 */
async function isLocalOnly(id: string): Promise<boolean> {
  const known = localOnlyEvents.get(id);
  if (known !== undefined) return known;

  // One request per event however many screens ask at once, which on an event page is
  // several within the same tick.
  let asking = askingLocalOnly.get(id);
  if (!asking) {
    asking = apis.local
      .get<{ local_only?: boolean }>(`/api/events/${encodeURIComponent(id)}`)
      .then(({ data }) => data?.local_only === true)
      .catch(() => false)
      .then((localOnly) => {
        localOnlyEvents.set(id, localOnly);
        askingLocalOnly.delete(id);
        return localOnly;
      });
    askingLocalOnly.set(id, asking);
  }
  return asking;
}

/**
 * Whether this machine holds the lease on the race.
 *
 * Asked of the machine, and that is the point rather than a shortcut: the question is not
 * "who is running this race" but "is it *me*", and the machine answers that from the lease
 * it holds under its own instance id. Asking the cloud would be asking the server this is
 * meant to decide whether to talk to, and would answer the wrong question besides — a lease
 * naming some other laptop looks identical from here to no lease at all.
 */
async function mastersHere(id: string): Promise<boolean> {
  const known = masteredHere.get(id);
  if (known && Date.now() - known.at < MASTERSHIP_GOOD_FOR) return known.here;

  let asking = askingMastership.get(id);
  if (!asking) {
    asking = apis.local
      .get<{ is_master?: boolean }>(`/api/events/${encodeURIComponent(id)}/master`)
      .then(({ data }) => data?.is_master === true)
      // A machine that cannot answer is not one that is running a race. Falling back to
      // "no" sends the write to the cloud, which either takes it or refuses it with the
      // reason — both better than sending it here, where nothing would receive it.
      .catch(() => false)
      .then((here) => {
        masteredHere.set(id, { here, at: Date.now() });
        askingMastership.delete(id);
        return here;
      });
    askingMastership.set(id, asking);
  }
  return asking;
}

/** Where this event is answered, asking the machine for whatever nobody has said yet. */
export async function eventPlacement(id: string): Promise<EventPlacement> {
  if (await isLocalOnly(id)) return "local";
  return (await mastersHere(id)) ? "cloud_local_master" : "cloud";
}

/**
 * Where the **authority** on an event lives, which is not always where it is answered.
 *
 * Almost everything about a race being run on this machine is answered by this machine —
 * that is what `cloud_local_master` means, and it is what keeps a venue working with no
 * uplink. The lease is the exception, and it is worth being exact about why.
 *
 * Every machine has a master store, but only one of them decides: a running master asks the
 * deployment on every tick whether it still holds the claim (`steel_event::sync`, and its
 * header says so in as many words — *a machine does not decide for itself that it is the
 * master*). So a release sent to the machine writes a record nothing reads. It answers
 * `200`, the machine goes on heartbeating the deployment's lease, and the race stays taken
 * with a screen saying it was given back. Found exactly that way.
 *
 * A `local` event has no deployment and no second opinion, so its own machine is the
 * authority. Everything else answers here for speed and there for truth.
 */
export async function eventAuthorityBase(id: string): Promise<string> {
  if ((await eventPlacement(id)) === "local") return "";
  return cloudBase();
}

/** `/api/events/{id}`, and everything under it. The list itself is not event-scoped. */
const EVENT_SCOPED = /^\/api\/events\/([^/?#]+)/;

/**
 * Send a request about a cloud event to the cloud, rather than to whoever served the page.
 *
 * This is the whole of the routing, and it is here rather than at eighty call sites for one
 * reason: *every* request about an event has to obey it, and a rule spread over eighty
 * copies is a rule that is right in seventy-nine. The call sites keep saying what they mean
 * — `online` is still "the server this event belongs to" — and this is what makes that true
 * inside the app, where the server that served the page is the machine.
 *
 * Only `cloud` leaves this machine. `local` never had anywhere else to go, and
 * `cloud_local_master` is a race this machine is *running*: the deployment refuses race-day
 * writes to it from anywhere else while the lease is live, and the machine is what keeps
 * working when the venue's uplink does not, so sending its own screens across the internet
 * to be refused would be exactly backwards.
 *
 * Three things it deliberately does not touch. A request already carrying an absolute URL
 * has said where it is going. Anything asked of `apis.local` is asked of *this machine* on
 * purpose — the lease, the outbox, backups, the station, `join` — and rewriting it would
 * ask the cloud about the machine. And a page that is not on a machine has one server
 * anyway.
 */
async function sendToWhereTheEventIs(
  config: InternalAxiosRequestConfig,
): Promise<InternalAxiosRequestConfig> {
  if (!onAMachine()) return config;
  const url = config.url ?? "";
  if (/^[a-z][a-z0-9+.-]*:/i.test(url)) return config;
  const scoped = EVENT_SCOPED.exec(url);
  if (!scoped) return config;

  if (answeredHere(await eventPlacement(decodeURIComponent(scoped[1])))) return config;
  const base = await cloudBase();
  // No cloud configured. Leaving it relative asks the machine, which is where a copy of
  // this event is; refusing outright would take the screen away from somebody whose only
  // problem is a deployment nobody has named yet.
  if (base) config.baseURL = base;
  return config;
}

/**
 * Names the screen a read is made for — `sync-dialog`, `changes-page` — so the statistics can
 * tell what each costs on a route several screens read (`steel_event::stats::VIEW_HEADER`).
 */
export const VIEW_HEADER = "X-Steel-View";
export const forView = (view: string) => ({ headers: { [VIEW_HEADER]: view } });

/**
 * Which tab asked (`X-Steel-Client`, for the event's journal — `lib/journal`) and what it runs
 * on (`X-Steel-Device`, for the history — `lib/deviceCode`). Every request of the clients here
 * carries them; a request made outside them — a change sent straight to the machine running
 * the race — adds them itself, or the history names nobody's device.
 */
export function identityHeaders(): Record<string, string> {
  const headers: Record<string, string> = { "X-Steel-Client": journalClient(), "X-Steel-Device": deviceCode() };
  // Which build is asking: a server answers the two minor versions before its own
  // (`steel_event::compat`), and says so where this one is older.
  if (typeof __APP_VERSION__ === "string") headers["X-Steel-Version"] = __APP_VERSION__;
  // And the organisation this browser acts as — `lib/actingOrg`, `docs/ACTING_AS.md`.
  const acting = actingOrg();
  if (acting) headers["X-Steel-Acting-Org"] = acting;
  return headers;
}

/** When a request left, for `lib/perf` — set last, so waiting for a token is not counted. */
const SENT_AT = Symbol("sentAt");
type Timed = { [SENT_AT]?: number };

function timeTheAnswer(config: InternalAxiosRequestConfig | undefined, answered: boolean) {
  const sentAt = (config as Timed | undefined)?.[SENT_AT];
  if (!config || sentAt === undefined) return;
  requestEnded();
  if (answered) {
    const view = config.headers?.get?.(VIEW_HEADER);
    measureRequest(config.method, config.url, performance.now() - sentAt, typeof view === "string" ? view : undefined);
  }
}

function makeApi(baseURL: string, routeByEvent: boolean): AxiosInstance {
  const instance = axios.create({ baseURL });
  // The app's debug throttle (`lib/throttle`): added first, so it runs last on the way out and
  // first on the way back, and the timings below include it.
  instance.interceptors.request.use(throttleRequest);
  instance.interceptors.response.use(throttleResponse);
  // A server refusing this build's version is remembered, for the banner that says so.
  instance.interceptors.response.use(undefined, (error: unknown) => {
    if (axios.isAxiosError(error)) noteUpdateRequired(error.response?.status, error.response?.data);
    return Promise.reject(error);
  });
  // Interceptors run last-added first, so this one runs after the token is attached.
  instance.interceptors.request.use((config) => {
    // The journal's own delivery is not something a screen waits for.
    if (config.url?.endsWith("/journal")) return config;
    (config as Timed)[SENT_AT] = performance.now();
    requestStarted();
    return config;
  });
  if (routeByEvent) instance.interceptors.request.use(sendToWhereTheEventIs);
  instance.interceptors.request.use(attachToken);
  // A public event's password, where this browser was given one (`lib/eventPassword`).
  instance.interceptors.request.use((config) => {
    const password = eventPasswordFor(config.url);
    if (password) config.headers.set(EVENT_PASSWORD_HEADER, password);
    return config;
  });
  // Which tab asked, and what it runs on — `identityHeaders`.
  instance.interceptors.request.use((config) => {
    for (const [name, value] of Object.entries(identityHeaders())) config.headers.set(name, value);
    return config;
  });
  instance.interceptors.response.use(
    (response) => {
      timeTheAnswer(response.config, true);
      const auth = response.config.headers.get("Authorization");
      rememberRoute(response.config.url, response.config.baseURL, typeof auth === "string" ? auth : null);
      return response;
    },
    (error) => {
      // Refused or unreachable is not a timing, but the request is over either way.
      if (axios.isAxiosError(error)) timeTheAnswer(error.config, error.response !== undefined);
      // Unreachable never reached a server's journal, so the page says it. Only about an
      // event: a page abandoning a poll is not an error, and nor is asking whether there is
      // an app on this desk.
      if (
        axios.isAxiosError(error) &&
        !error.response &&
        error.code !== "ERR_CANCELED" &&
        EVENT_SCOPED.test(error.config?.url ?? "") &&
        !error.config?.url?.endsWith("/journal")
      ) {
        journal("error", {
          request: `${error.config?.method?.toUpperCase() ?? "GET"} ${error.config?.url ?? ""}`,
          message: error.message.slice(0, 200),
        });
      }
      return Promise.reject(error);
    },
  );
  instance.interceptors.response.use(refuseTheShell);
  return instance;
}

export const apis: Record<Backend, AxiosInstance> = {
  local: makeApi(API_BASE_URLS.local, false),
  online: makeApi(API_BASE_URLS.online, true),
};
