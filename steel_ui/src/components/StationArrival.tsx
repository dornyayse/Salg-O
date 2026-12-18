import { useEffect, useRef } from "react";

import { useStationDevices, useStationStatus } from "@/api/station";

/** How often the machine is asked what is plugged in, while no station is connected. */
const WATCH_MS = 2000;

/**
 * **A station plugged into this machine is noticed, not waited for.** While a race is open on
 * a machine and no station is connected, what is plugged in is asked every two seconds, and a
 * SPORTident station that appears opens the station's setup (`onArrive`), on its cable tab with
 * that station already picked — one press from connecting it. A cable pulled and put back at a
 * finish is the commonest thing to happen to a station, and the setup used to look only when
 * somebody opened it.
 *
 * Only stations the machine names as SPORTident and can open: anything else plugged in is not
 * a station, and one with no driver is said in the setup, where the link to the driver is.
 * Each arrival opens it once; unplugged and plugged back in, it opens again. Rendered by the
 * bar's station pill, so it watches on every page of the race and nowhere else.
 */
export function StationArrival({ onArrive }: { onArrive: () => void }) {
  const status = useStationStatus(true);
  const active = status.isSuccess && !status.data?.connected;
  const devices = useStationDevices(active, "local", active ? WATCH_MS : undefined);
  const announced = useRef(new Set<string>());

  const stations = active
    ? (devices.data?.devices ?? []).filter((device) => device.sportident && !device.unavailable)
    : [];
  const present = stations.map((s) => s.id).join("\n");

  useEffect(() => {
    if (!active) return;
    const here = new Set(stations.map((s) => s.id));
    // Gone again: it opens the setup afresh when it comes back.
    for (const id of [...announced.current]) if (!here.has(id)) announced.current.delete(id);
    const fresh = stations.filter((s) => !announced.current.has(s.id));
    for (const station of fresh) announced.current.add(station.id);
    if (fresh.length) onArrive();
    // eslint-disable-next-line react-hooks/exhaustive-deps -- what is plugged in, by id
  }, [present, active]);

  return null;
}
