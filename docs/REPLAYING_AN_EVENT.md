# Replaying an event

How a race day is recorded so it can be played again afterwards, faster, as a multi-user
Playwright run, and how to do the replay. The recording is `steel_event/src/journal.rs` (server)
and `steel_ui/src/lib/journal.ts` (page); the change trail (`audit.rs`) is the third source and
was there already.

## What is recorded

One stream per event, read back as JSON lines by `GET /api/events/{id}/journal?from=&to=`
(managers of the event; `changes=false` leaves the trail out). Every line has `at` (the
server's clock, ms), `kind`, and `uid` and `client` where known. `client` is the **tab**: random
per tab, sent as `X-Steel-Client` on every request and with every page report, so one person on
two phones is two clients and a phone and a laptop signed in as the club are two clients.

| `kind` | Written by | What it holds |
|---|---|---|
| `session` | page, once per event per tab | environment (`ONLINE`, `APP`, `APP_HTTP`, `APP_MOBILE`), version, viewport, DPR, touch, user agent, language, time zone, station mode |
| `nav` | page | every route resolved (`to`), the first one included |
| `click` | page | anything pressable: `role`, `name` (what `getByRole` finds it by), `dialog` it was in, `row` text and `row_id` it was on, `checked`, `href` |
| `input` | page | a field's value once typing pauses (700 ms) or it changes: `role`, `name`, `value` (200 chars), the same context |
| `station` | page | a card from a station: at the start (`mode: start`, `card`, then the `outcome` — `started`, `already`, `early`, `unknown`, `no_round` — with `competitor_id`, `stage_id`), at the finish (`mode: readout`, `card`, `readout_id`, `punches` when 40 or fewer) |
| `error` | page | an uncaught error, or a request that reached no server |
| `request` | server | each write: `method`, `route` template, `path`, `query`, `status`, `ms`, `op_id`/`op_label`, `body` (64 KB, JSON with anything named like a password, token, phrase or key blanked) |
| `reads` | server | reads folded per tab, route and minute: `minute`, `route`, `count`, mean `ms`, `failed` |
| `change` | the trail, merged in | each `ChangeRecord`: `target`, `source`, `op`, `prev_value`, `new_value` |

Every page line also has `t` (the page's clock, ms), `seq` (its order within the tab) and
`path`. The gap between `t` and `at` is the device's clock against the server's plus up to ten
seconds of batching; the start check runs on the device's clock, so keep `t`.

`op_id` joins a press to its writes: a `click` followed by `request`s carrying one `op_id`, and
`change`s carrying the same, are one act.

## What is not

- **Reads as individual requests.** Folded per minute — enough to reproduce the load, not the
  order of two polls.
- **Text in password fields**, one-time codes, anything under `data-journal="off"`, and the
  sign-in pages (they are about no event).
- **Drags, scrolls, hovers and long presses.** A reorder by drag shows as its `request`.
- **Pages about no event** — the events list, organisations, super-admin.
- **The other server's half of a borrowed race.** Requests go where the event's requests go,
  so a race run on a laptop has its journal on the laptop, and a cloud page of it sends its
  page reports to the machine too while the machine answers. A replay of such a day exports
  from the machine (and from the cloud for anybody who used it before or after the loan) and
  merges by `at`. The journal is not replicated.
- Kept **90 days** (`RETENTION_DAYS`), then pruned.

## Replaying it

What an agent does with an export, in order.

1. **Seed a copy on another deployment.** Never the original: import its export
   (`GET /api/events/{id}/export`) into the test deployment or a local stack
   (`POST /api/events/import`). On the same deployment the import refuses, because the id is
   taken. Then roll the copy back to the start of the window: the original's
   `GET /api/events/{id}/diff?since={from}` gives each touched document's `before`; write those
   back (and delete the ones whose `before` is null) as one operation.
2. **One browser context per `client`**, made from its `session` line: viewport, DPR, touch,
   `isMobile` when touch, locale and time zone. Sign each in as a test account holding the
   same role on the copy as its `uid` held on the original (the role is on the event's
   members; a venue name like `Anna#546` is a venue sign-in on a machine). Set
   `localStorage["steel.replay"] = "1"` before the first page load.
3. **Play each client's lines in `seq` order**, scheduled by `at` from the window's start
   divided by the speed-up, with all clients on one clock so their interleaving is kept:
   - `nav` → `page.goto(to)` (the same slug, since the import keeps it);
   - `click` → `getByRole(role, { name })`, inside `getByRole("dialog", { name: dialog })`
     when there is one and filtered by `row` text when there is one;
   - `input` → `fill(value)` on the field found the same way;
   - `station`, `mode: start` without an `outcome` → `window.__steelReplay.startCard(card)`;
     the line with the `outcome` is what to assert;
   - `station`, `mode: readout` → `window.__steelReplay.readout({ card_number, punches })`;
   - `reads` → nothing to do: the pages poll by themselves; compare counts as load.
4. **Assert against the original**, per op: the `request` lines' `status` and the `change`
   lines' `new_value` for the same `op_id`, matched by press. A different status, a missing
   change or one on another document is a difference worth reporting; ids made fresh on the
   copy (a new entry's id) are expected to differ.

A wait shortened by the speed-up changes what the clock-driven screens see — the start's call
minute, DNS by the clock — so a run that asserts those keeps real time for the start window
or moves the copy's round zero by the same factor.

## Where the pieces are

| | |
|---|---|
| Server recording, export | `steel_event/src/journal.rs` (`EVENT_JOURNAL_PATH`) |
| Mounted | `http::serve_router_for` (the layer), with the event routes on both servers (the route) |
| Page recording | `steel_ui/src/lib/journal.ts`, started in `router.tsx` |
| The tab header | `steel_ui/src/api/client.ts` |
| Station lines | `api/stationReads.ts`, `api/readouts.ts`, `api/startTicks.ts` |
| A replay's station | `steel_ui/src/lib/replayHooks.ts` |
