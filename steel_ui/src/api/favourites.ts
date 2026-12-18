import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import * as React from "react";

import { readLocalFavourites, forgetLocalFavourites } from "@/lib/favouriteEvents";

import { apis } from "./client";
import { EVENTS_PATH } from "./events";
import { cloudBase } from "./pairing";

/** The caller's starred ids — mirrors `steel_event::api::FAVOURITE_EVENTS_PATH`. */
export const FAVOURITE_EVENTS_PATH = "/api/events/favourites";

/**
 * Where the stars live: the deployment, wherever the page is being served from.
 *
 * A star is a fact about the *account*, and the account is the cloud's. In a browser on
 * the deployment that is the relative path and this resolves to nothing. Inside steel_app
 * a relative `/api` is the machine's own database, so a star made at the venue would land
 * on that laptop and be invisible from the phone and from home — which is the split this
 * whole change was made to close. So the app addresses the cloud, exactly as
 * `useMachineEvents` does for the list itself.
 *
 * A machine with no cloud configured gets the relative path back and keeps its stars
 * locally, which is the only honest answer for a race that exists on one laptop.
 */
async function starsBase(): Promise<string> {
  return (await cloudBase()) ?? "";
}

/**
 * The races somebody has starred, on their account.
 *
 * ## Why this left the browser
 *
 * It was `localStorage`, and the reasoning was sound while the *interface* paged the list:
 * a star is a convenience, nobody else needs it, and losing one costs a click. Server-side
 * paging broke it. A star lifts a race to the top of the list, and once the server decides
 * which twenty rows the list holds, a star it cannot see lifts nothing — a starred race on
 * page seven would stay on page seven, which is the feature failing at the one moment it
 * exists for.
 *
 * The thing gained along the way is the one the old note said would be worth having: a
 * star made on the club laptop is there on the phone at the venue.
 *
 * ## Optimistic, because a star is not a decision
 *
 * The filled star appears on the press and the request follows. A failure puts it back and
 * says nothing: starring is not an act anybody needs confirming, and a toast for it would
 * be noise on every press.
 */
export function useFavouriteEvents(uid: string | null | undefined) {
  const queryClient = useQueryClient();

  const query = useQuery({
    queryKey: ["favourites", uid],
    // Signed out there is no account to hold them, so there is nothing to ask for.
    enabled: Boolean(uid),
    // Inside the app the cloud is across a network that is often not there. A star is not
    // worth a retry storm, and an unreachable cloud reads as "none starred" rather than as
    // an error on a page about races.
    retry: false,
    queryFn: async () => {
      const { data } = await apis.online.get<string[]>(`${await starsBase()}${FAVOURITE_EVENTS_PATH}`);
      return data;
    },
  });

  const set = useMutation({
    mutationFn: async ({ eventId, starred }: { eventId: string; starred: boolean }) => {
      const { data } = await apis.online.put<string[]>(
        `${await starsBase()}${EVENTS_PATH}/${eventId}/favourite`,
        { starred },
      );
      return data;
    },
    onMutate: ({ eventId, starred }) => {
      const key = ["favourites", uid];
      const previous = queryClient.getQueryData<string[]>(key) ?? [];
      const next = starred
        ? [...new Set([...previous, eventId])]
        : previous.filter((id) => id !== eventId);
      queryClient.setQueryData(key, next);
      return { previous };
    },
    onError: (_error, _variables, context) => {
      if (context) queryClient.setQueryData(["favourites", uid], context.previous);
    },
    onSuccess: (ids) => {
      queryClient.setQueryData(["favourites", uid], ids);
      // The list is ordered with these lifted to the front, so it is now wrong.
      void queryClient.invalidateQueries({ queryKey: ["events"] });
    },
  });

  useMigrateLocalFavourites(uid, query.data, set.mutateAsync);

  const ids = React.useMemo(() => new Set(query.data ?? []), [query.data]);
  const toggle = React.useCallback(
    (eventId: string) => set.mutate({ eventId, starred: !ids.has(eventId) }),
    [ids, set],
  );

  return { ids, toggle };
}

/**
 * Carries stars made before this moved to the server up to the account, once.
 *
 * Only when the account holds none: somebody who has already starred things here has an
 * answer, and a stale browser copy from another machine must not add to it. Once sent, the
 * local bucket is dropped, so this cannot run twice and cannot resurrect a star that was
 * deliberately removed later.
 */
function useMigrateLocalFavourites(
  uid: string | null | undefined,
  held: string[] | undefined,
  send: (input: { eventId: string; starred: boolean }) => Promise<unknown>,
) {
  const done = React.useRef(false);
  React.useEffect(() => {
    if (!uid || done.current || held === undefined || held.length > 0) return;
    const local = readLocalFavourites(uid);
    if (local.size === 0) {
      // Nothing to carry over, but the bucket can still go — it will never be read again.
      forgetLocalFavourites(uid);
      return;
    }
    done.current = true;
    void (async () => {
      for (const eventId of local) {
        // One at a time and failures ignored: a star that does not make it across is a
        // click to redo, and stopping the page over it would be the wrong trade.
        try {
          await send({ eventId, starred: true });
        } catch {
          /* keep going */
        }
      }
      forgetLocalFavourites(uid);
    })();
  }, [uid, held, send]);
}
