# A race's public page

`/events/{slug}/info` — what a race is, for whoever may read it: a spectator on a public race, a
runner with its password, a helper with a role on a private one. Modelled on the federation's
event page (MTFSZ adatbank), with steel's own results in place of uploaded result files.

## What it shows, and where each comes from

| | From |
|---|---|
| Name, days, organisers | the race (`Event::days`, `Event::organisers`) |
| Rounds — day, hour, name — each with its results and start list | the format: `Format::rounds_collection` names the collection, `Format::rounds` reads it (multiday: its stages); where a round's results and start list are on the public results page is the format's too (`FormatDefinition.publicLinks`) |
| Venues, with a map | `Event::info.venues` — the race's, or one round's |
| Entry periods | `Event::info.entry_periods` |
| Links | `Event::links` (Livelox, MTFSZ Admin, e-nevezés) and `Event::info.links`, named, the race's or a round's |
| Documents | `Event::documents`, the bytes in the file store (`org_files::FileStore`) |
| Logo | the picture store (`avatars`, `event:{id}`), shown by the race's id alone, never its slug; its shape kept |

The rounds are worked out by the server for the one-race route (`GET …/public`), because a visitor
may read the page without being allowed to read the race's data. A directory listing carries
none of this.

**The organisers' home page says the same in short** (`EventInfoCard`): days, the race's own venues and
its organisers from this page's answer, the level and template from the settings, and the counts the
format names (`FormatDefinition.aboutCounts`), each linked to its screen.

## Rules

- **Shown, never access.** Nothing here changes who may do what; organisers are names, access is
  the race's own tab (`docs/ACTING_AS.md`).
- **Managers write it**, on the race's "Versenyoldal" page: `PUT …/info` (venues, periods, links,
  whole) and `POST`/`PATCH`/`DELETE …/documents`. Mounted by steel_online alone — the page is the
  cloud's, and a machine has no file store.
- **Documents are PDFs and pictures**, at most 20 MB and fifty a race, downloaded by whoever may
  read the race and served inline under a sandboxing policy, so a file is never a page that runs
  as steel. Listed apart from `info`, so saving the venues cannot overwrite an upload in between.
- **The map is Google's, behind the consent** (`consent/`, "Térképek"): a placeholder with a way
  to load it, and a plain Google Maps link that needs nothing. The apps ask no consent and show
  the link only. The map is the Maps Embed API — free, without limit — with the browser key in
  `VITE_GOOGLE_MAPS_EMBED_KEY` (repository variable `STEEL_GOOGLE_MAPS_EMBED_KEY` for deploys,
  `steel_ui/.env.local` on a development stack), restricted in Google Cloud to that API and our
  domains; with no key it falls back to Google's undocumented keyless embed.
- **Several venues are one OpenStreetMap map** (`VenuesMap.tsx`, Leaflet, loaded lazily) once
  two or more have coordinates, because the Embed API shows one place and Google's scriptable
  map is metered (10,000 loads a month free, then paid). Behind the same consent — the tiles
  come from the OpenStreetMap Foundation's servers, which see the visitor's address, and the
  privacy page names them. One marker per spot, listing every venue at it. Tiles from
  `tile.openstreetmap.org` (attribution, light use) unless `VITE_OSM_TILE_URL` names another
  server. Venues with only an address are not on it: placing one needs geocoding, not done.
