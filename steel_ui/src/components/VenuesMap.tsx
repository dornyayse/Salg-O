import "leaflet/dist/leaflet.css";

import L from "leaflet";
import { useEffect, useRef } from "react";

/**
 * Every venue of a race on one map — OpenStreetMap through Leaflet, because Google's free
 * Embed API shows one place per map and its scriptable one is metered (`docs/RACE_PAGE.md`).
 * Loaded lazily, and only behind the consent's "Térképek": the tiles come from the
 * OpenStreetMap Foundation's servers, which see the visitor's address.
 */
export interface PlacedVenue {
  name: string;
  /** The round it belongs to, or the address — the marker's second line. */
  detail?: string;
  lat: number;
  lon: number;
}

/**
 * The tiles' address. OpenStreetMap's own servers by default, which ask for attribution and
 * light use — a race page is that; `VITE_OSM_TILE_URL` points elsewhere (a hosted provider,
 * our own) when it is not.
 */
const TILES = import.meta.env.VITE_OSM_TILE_URL || "https://tile.openstreetmap.org/{z}/{x}/{y}.png";

/** A pin in the page's own colour, drawn rather than loaded: Leaflet's default marker is an
 *  image whose address a bundler rewrites, and a missing marker is a map of nothing. */
const PIN = L.divIcon({
  className: "",
  html: `<svg viewBox="0 0 24 32" width="24" height="32" style="filter:drop-shadow(0 1px 1px rgb(0 0 0 / .35))"><path d="M12 0C5.4 0 0 5.2 0 11.7 0 20.4 12 32 12 32s12-11.6 12-20.3C24 5.2 18.6 0 12 0z" fill="var(--primary, #16a34a)"/><circle cx="12" cy="11.5" r="4.5" fill="#fff"/></svg>`,
  iconSize: [24, 32],
  iconAnchor: [12, 32],
  popupAnchor: [0, -28],
});

export default function VenuesMap({ venues, title }: { venues: PlacedVenue[]; title: string }) {
  const box = useRef<HTMLDivElement>(null);
  // Compared by value: a caller building the list inline hands a new array every render.
  const key = JSON.stringify(venues);

  useEffect(() => {
    if (!box.current) return;
    const map = L.map(box.current, {
      // The page scrolls past the map; a wheel that zoomed it instead would trap the reader.
      scrollWheelZoom: false,
      attributionControl: true,
    });
    L.tileLayer(TILES, {
      maxZoom: 19,
      attribution: '&copy; <a href="https://www.openstreetmap.org/copyright" target="_blank" rel="noreferrer">OpenStreetMap</a>',
    }).addTo(map);
    const placed: PlacedVenue[] = JSON.parse(key);
    // One marker per spot: two rounds from one car park are two venues at one point, and
    // stacked pins would show only the top one's name.
    const spots = new Map<string, PlacedVenue[]>();
    for (const v of placed) {
      const at = `${v.lat},${v.lon}`;
      spots.set(at, [...(spots.get(at) ?? []), v]);
    }
    for (const here of spots.values()) {
      // Built as nodes, not HTML: a venue's name is whatever an organiser typed.
      const popup = document.createElement("div");
      popup.style.display = "grid";
      popup.style.gap = "6px";
      for (const v of here) {
        const item = document.createElement("div");
        const name = document.createElement("strong");
        name.textContent = v.name;
        item.append(name);
        if (v.detail) {
          const detail = document.createElement("div");
          detail.textContent = v.detail;
          item.append(detail);
        }
        popup.append(item);
      }
      const label = here.map((v) => v.name).join(" · ");
      L.marker([here[0].lat, here[0].lon], { icon: PIN, title: label, alt: label }).bindPopup(popup).addTo(map);
    }
    // Every venue in view, but not so close that two in one village fill the map with a car park.
    map.fitBounds(L.latLngBounds(placed.map((v) => [v.lat, v.lon] as [number, number])), {
      padding: [32, 32],
      maxZoom: 15,
    });
    return () => {
      map.remove();
    };
  }, [key]);

  return (
    <div
      ref={box}
      role="region"
      aria-label={title}
      // `isolate` keeps Leaflet's own z-indexes (up to 1000) under the page's dialogs and bar.
      className="isolate z-0 aspect-[4/3] w-full overflow-hidden rounded-lg border sm:aspect-video [&.leaflet-container]:font-sans [&.leaflet-container]:text-sm"
    />
  );
}
