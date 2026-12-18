# Archiving races out of Redis, and the bin

Redis is the system of record and the line of the bill that grows: every race stays in it, at
≈35–50 KB per runner per race day (`DEPLOY_AZURE.md`, *What it costs*). With a race every weekend
the deployment needs a 3–12 GB tier within four years, against a budget of $2000 a year. A race
finished months ago is read rarely and written never, and blob storage costs cents per gigabyte.
This is how one leaves Redis and comes back.

## What a race holds (measured, 2026-12-07)

| Race | Runners | In Redis |
|---|---|---|
| Salgó Kupa 2026, replayed with a tent | ~170 entries | 5.8 MB |
| A 600-runner race day, tent and two start desks through the cloud | 600 | 31 MB |
| A mikrosprint (Gál Gépszer Kupa) | ~60 | 1.1 MB |

Every key of a race carries its slug as the hash tag (`{slug:namespace}:key`), and there are
two kinds only: JSON documents, and the sorted sets that list a namespace's keys (`__keys`).
Of the 31 MB, **18 MB is the sync's own bookkeeping** — the cloud's queue, the lease and the
sessions, and the change history and time index the tracker keeps for each — which no screen
reads: the race's history merges the event, its card reads and its format's collections only.

Two more findings from the same measurement:

- **Deleting a race frees nothing.** `EventStore::delete` removes the event document and its
  index entry; its entries, card reads and history stay — which is what lets the delete be undone
  from the history. On the test system 157 of 260 races with data had been deleted, holding
  167 MB, a fifth of all race memory. Demo races that expire go the same way.
- **Outside races**, the page journal (90 days), the statistics (30 days) and the competitor
  register level off; they are not this document's subject.

## The rule it must keep

**A change log is never pruned** (`PERFORMANCE.md`, *Rules this rests on*): the snapshot cache
takes a namespace's log length as its revision, and a shorter log could repeat one. So nothing
here trims a log. A race leaves Redis **whole** and comes back **byte for byte** — every key with
the value it had — so every log has the length it had, and a cached snapshot of it is either
dropped or exactly right.

## Part 1 — the sync's bookkeeping stops keeping a history

The queue, the lease and the sessions are written tracked today, so each write adds a change
entry and a time-index entry nobody reads. Written untracked from now on, a race day costs a
third to a half less: 31 MB → ~15 MB for the 600-runner day, 5.8 → ~3.7 MB for Salgó (the
documents themselves stay; their history goes).

- Not event data, so the cache rule does not apply: the snapshot cache covers the format's
  collections and the card reads, never these.
- One thing listens to those writes: a queued change or a lease moving wakes the tent's held
  collection (`live::queue_waiter`), through `Core::changes`, which only tracked writes announce.
  Untracked writes in these namespaces must announce too — a `Core::announce` callable for them,
  or `set_untracked_announced`.
- Existing races keep the history they have (never pruned); they shrink when they are archived.

**Built** (2026-12-07). The queue's listing was cached on its log's length (`kept.rs`), so an
untracked queue stamps a `_revision` token after each write instead; a session's position is
handed out by the backend's own atomic increment (`Core::num_incr_untracked`) — on redb that
needed the read moved inside the write transaction, which it had not been.

## Part 2 — the archive

`steel_event/src/archive.rs`, steel_online only. Decided 2026-12-07: a race is split
three ways — **what organisers work with** (every key of it: entries, card reads, history, the
sync's bookkeeping; ~99%), **who may reach it** (the event document: members, grants,
visibility, passwords, the race page; a few KB) and **what competitors read** (results and start
lists, worked out from the first on every request, never stored). The first leaves Redis on a
**sliding window of three days**; the second never does; the third is **answered from the
archive file** without bringing the race back.

### When a race goes

An hourly sweep archives a race nobody holding a role on it has touched for **3 days**
(`STEEL_ARCHIVE_IDLE_DAYS`), by `crate::activity`'s record: every write, every opening, and —
at most hourly per process (`archive::used`) — every *organising* request from somebody holding
a role: a member, a club's grant, an administrator, a key acting as one of them, a machine
following it. Reading its page or results is not organising it, whoever does it. Never a demo (demos delete themselves),
a machine's own race, or a race a machine holds the lease of. At most 20 a pass. An
administrator can archive one now (`POST {EVENTS_PATH}/{id}/archive`).

### What is written

One file per race at a time, `{event id}/{archived-at}.jsonl.gz`, in the `archive` container of
the files account (`STEEL_ARCHIVE_AZURE_CONTAINER`; `STEEL_ARCHIVE_DIR`, or `archive/` beside
`STEEL_FILES_DIR`, elsewhere) — removed when the race comes back, written anew when it next
goes. The first line is a manifest — version, event id, slug, key count, steel's version; then one
line per key, `{"k", "t": "json", "v"}` or `{"k", "t": "sorted_set", "m": [[member, score], …]}`.
Logical, not Redis's `DUMP`, so redb or a later Redis reads it too
(`Database::export_prefix` / `import_raw`).

### The order, which is the whole of the safety

1. **Freeze**: a mark `{phase: archiving}` under `archived_events`. Every replica re-reads the
   marks every 15 s, and its gate answers a write to a frozen race `503` with `Retry-After`.
2. Wait 20 s, so every replica has seen it; give up (and unfreeze) if anybody touched the race
   meanwhile, or a machine took it.
3. Read every key of the race (its hash tag `{slug:`), write the file, **read it back**: the
   hash, every line, the key count, and equal to what was read.
4. Re-read the event document — if another replica archived it meanwhile, drop this copy — and
   write `archived: {at, blob, sha256, keys, bytes, by}` on it; the mark becomes `archived`.
5. Delete the keys.

Without the freeze, a write landing during the copy would be deleted with the keys — harmless
after sixty days, likely after three. Marking always precedes deleting, which is what makes two
replicas sweeping at once safe. A crash before 4 leaves the race whole (a freeze older than ten
minutes is lifted by the hourly pass); between 4 and 5, keys nobody reads, holding what the file
holds.

### An archived race

- **Stays listed**, its address works, its access is decided as before — the document stays.
- **What the archive answers, it answers to everybody, organisers included** — the race itself,
  its page, its results (`open_while_archived`). `format_host::invoke` hands the format a snapshot
  built from the file (`archive::snapshot`, the last sixteen kept in memory), so `public_view`,
  the TV board and the race page's results answer exactly as they did. Reading them brings
  nothing back (decided 2026-12-08: "only if I would go to organiser view").
- **Organising it brings it back** (`archive::admit`, called by `events_http::authorize` and
  `authorize_public`): somebody holding a role asking for what only the file holds — a
  collection, the card reads, the history, a write — waits a second or two and is answered from
  the race as it was. The interface's organiser view asks once on opening (`archive/return`);
  somebody with no role is refused and sees `ArchivedRace`, everybody else's request answers
  `409 {archived: true}`. A return that fails answers the same, and the next request tries again.
- **The gate** (`archive::guard`, at the serving edge inside the slug's translation) refuses
  writes during a freeze, answers the uncredentialled itself, and tells `admit` whether the
  request is one an archived race answers.

### Bringing it back

`archive::ensure_live`, under the race's **lock** (`archive::locked`, a counter under
`archive_locks`: whoever raises it to one holds it, a holder silent for a minute is taken over),
so two requests arriving together restore it once. Download, check the hash, remove whatever
appeared under the race meanwhile (a listing leaves an empty key index that would hide the
documents coming back), write every key back exactly, clear the marks, stamp `returned_at`, touch
its activity — the window starts again — and delete the file.

## The bin

`steel_event/src/bin.rs`. **Deleting a race puts it in the bin for 90 days**, restorable by its
owners and administrators (`GET {EVENTS_PATH}/bin`, `POST …/bin/{id}/restore`, the *Lomtár* page);
then it is deleted for good — document, keys, file, logo, activity. Owners can delete one for good
sooner (`DELETE …/bin/{id}`). Who may is decided by `access::role_from_parts`, as on every
route, so an **API key never** lists, restores or empties the bin — it is never an owner — while
any request it makes to an archived race of its owner's brings that race back, as theirs would,
and so does every MCP tool. **A demo skips the bin**: deleted at once, data and all, by hand or
by `demo_expiry`.

The event document moves out of the events into `event_bin`, so every route, list and sync loop
sees the race as gone exactly as before. Where the server archives, its data follows into a file
and out of Redis a moment later, under the same lock as a restore. On a machine it stays in its
database.

**Races deleted before the bin** — their document gone, their data left — are taken in once per
deployment (`bin::adopt_orphans`): found by their keys' hash tag, recognised by the deletion
their document's history records (the document, when, by whom; a tag no deletion explains is
left alone), and given 90 days **from adoption**, so nothing deleted long ago disappears the day
this ships.

### How long it takes (measured 2026-12-07)

On this machine's Redis, in a release build (`archive::tests::archive_timing`, ignored, reads a
race and restores it into a scratch database), for the 600-runner race-day simulations recorded
before Part 1 — the worst case, with the sync's old history still in them:

| Race | Keys | JSON | File | Read | Pack | Write, read back, verify | Delete | Put back |
|---|---|---|---|---|---|---|---|---|
| cloud-down | 24 655 | 25.3 MB | 1.46 MB | 1.05 s | 2.25 s | 0.33 s | 0.06 s | 0.51 s |
| chrome-502 | 16 365 | 18.0 MB | 1.53 MB | 0.79 s | 1.61 s | 0.26 s | 0.05 s | 0.29 s |

So about four seconds to archive and under one to bring back, plus the blob's upload or
download and Azure's network to Redis — not measured, expected to add about a second. Packing
is CPU, about half of the whole, and runs on a blocking thread so the requests beside it carry
on. A race recorded after Part 1 is about half the size. The first look at an archived race's
results reads and unpacks its file (a fraction of a second); sixteen races' worth stay in
memory.

### In production (since 2026-12-07, 0.10.0)

`STEEL_FILES_AZURE_ACCOUNT=steelfiles` on the container app; the `archive` container on that
account, private, with the account's blob soft delete (14 days) behind it — files are never
overwritten, each archive has a new name, so versioning adds nothing; and the app's managed
identity holds *Storage Blob Data Contributor* on `archive` (as it does on `files`).

### Not done

- **The restore drill** does not yet load an archive into a scratch Redis.
- **The queue and sessions after a handover** were measured for deleting early: ~0.7 MB of a
  600-runner day once Part 1 stopped their history, archived three days later anyway — not worth
  the risk to a conflict still waiting for a decision.

## What it buys

| | Redis after 4 years of weekly 300-runner races | Monthly |
|---|---|---|
| As today | ~3 GB → B5 | ≈ €230 for Redis |
| Part 1 only | ~1.7 GB → B3 | ≈ €97 |
| Parts 1 and 2 (the last ~10 races live) | ~0.2–0.4 GB → B0/B1 | ≈ €24–47 |

The blobs: ~1–4 MB per race compressed, under 1 GB for 200 races — cents a month.
