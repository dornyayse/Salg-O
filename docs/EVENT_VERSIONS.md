# Event versions, migrations and settings

An event remembers which steel made it and which version its data has been brought to, and a
new version that changes how an event's data is kept says so as a **migration**. This is how
those run, what an event's settings are, and — at the end — the changelog of every versioned
migration.

## Versions

`Event::created_version` is the build that created it (`None`: before versions were recorded,
older than every migration). `Event::migrated_version` is the newest version a migration brought
it to. `Event::data_version` is the second, else the first.

## Migrations that run by themselves

The machinery is `steel_event::migrate` (the moves between formats came first; see
`steel_event/CLAUDE.md`). A migration that declares `version()` is **needed** while the event's
data version is below it.

- **On opening.** `GET {EVENTS_PATH}/{id}` runs every needed one, oldest first, as the system
  (`migrate::auto`) — only where `require_writable` passes, so a race a laptop is mastering is
  migrated by that laptop when it opens it, never by the cloud behind its back. One at a time
  per process.
- **Or not at all.** A plan may return `blocked`: something only a person can fix (a round with
  no date and no race date to derive one from). A blocked plan is never applied, automatically
  or by hand; the later migrations wait too. The event answers `migration_blocked` and the
  interface shows *Manual update required* once per session, and on the settings page.
- **Recorded.** Each run appends a `MigrationRecord` to `Event::migrations` — its label,
  changelog, from and to versions, who (empty: steel, on opening), when, the notes it wrote line
  by line, and the operation — in the **same operation** as its writes, so the event document
  changes once per run and the history shows one act. The settings page lists them
  (`EventVersionCard`).
- **Additive.** Like every migration: documents are written, nothing is deleted, the config's
  old answers stay where they were, unread.
- Reverting one is possible and pointless: its version goes back with it, and the next opening
  runs it again. Fix forward with a new migration.
- The event document is not replicated, so the record lives on the machine that ran it; the
  cloud's copy runs the same migration when it is next opened there, finds the documents already
  written, and records a run that wrote nothing.

## An event's days

`Format::event_days` names the collection and date field that say when an event runs (the
individual competition: `stages.date`). `event_days::touched` copies the first and last date onto
`Event::days` after every write funnel and every replication path that touches that collection,
untracked because it is derived. `api::event_date` prefers it to the config's date, which
formats without rounds still use.

## Settings

The schema config answered at creation is editable afterwards on the format's settings page
(`/settings`, Beállítások → Sablon), as a draft saved in one act. Managers, on a writable event only — the
event document is not replicated, so a change beside the master would never reach it.

- `POST {EVENTS_PATH}/{id}/settings/check` returns what would be stored and the format's
  `setting_consequences`; `PUT …/settings` refuses (409) consequences nobody confirmed.
- Answers merge over what is stored: a key no longer declared survives.
- A `creation_only` field (the date of the first round) seeds `starting_documents` and is
  neither stored nor a setting.
- The page also holds what the competition *is* — its name, who can read it, demo or real —
  in the same draft, saved through their own routes (rename, visibility, demo) with the
  confirmations they always had listed in the one dialog. Visibility and demo stay an owner's;
  a competition kept on one machine is never offered "public".
- A setting never writes documents.
- Leaving either settings page with unsaved changes asks first (`useLeaveGuard`): the app's own
  confirmation inside the app, the browser's prompt on a reload or a closed tab.

### One declaration, three views

A setting is declared once (`ConfigField`): which **step** asks it, whether a round may answer it
for itself (**`per_stage`**), and each answer as part of a sentence (`phrase`). The create screen,
the settings page and a round's own page are drawn from that by `steel_ui/src/components/settings`:
the sentences (`EventSchema::summary`), the steps (`EventSchema::steps`) and the table. Each
answer says whether it is the template's or set by hand.

A `per_stage` answer is the default of every round; a round's own is on its document under the
same key and wins (`helpers::round_setting`). A page taken away by a setting
(`hidden_when_setting`) goes only when every round answers so (`format_host::answers_everywhere`).
Saving asks about the rounds' answers with the rest (`rounds` in the request) and writes them as
ordinary changes to the rounds. A number emptied is no answer again.

### The settings there are

- **Registers** (`registers`, kind `Registers`): which competitor registers the event uses —
  the host fills in the options from `registry::SOURCES`, all ticked for a new event. Absent
  (every event from before it) means all of them; an empty list, none. Enforced by the host
  (`format_host::registers_of`): the entry desk's search, "Fill from the register", the entry
  import's matching and the IOF exports' club names only see the chosen ones, and the interface
  hides the register tools when there are none. Dropping one is confirmed, with how many
  entries are linked; they keep their ids and details.

- **Grid columns** (`columns`, kind `Columns`): per grid the format offers (the field's options:
  entries, classes, courses, rounds), each column `shown`, `hidden` (there, hidden until shown) or
  `off` (not there), and the grid's column order. Stored as `{collection: {field: state,
  "@order": [field…]}}`, only where it differs from the format's own (`@` starts no field name). The host serves the grids' columns with the question (`ConfigField::grids`) so
  every form can draw it, and reshapes the event's collection specs in `GET …/plugins` and in
  the columns a grid query returns (filters and sorts still see every declared column)
  (`steel_formats::apply_columns`): an off column is in no grid, column picker, filter or form. A
  sticky column is always there. The data stays; turning a column off that holds some is
  confirmed with the number of rows (`format_host::columns_turned_off`).

- A question whose options carry a `description` (`ConfigField::cards`) is asked as cards, one per
  answer, each saying what it does — the start times and maps below; the registers are cards too,
  one register or none for now (the answer stays a list).
- **Start times** (`use_start_times`), **Maps** (`use_maps`) and **Import and export**
  (`use_exchange`), yes or no, on by default: off takes the start rows, start list, start check
  and chasing-start stages — or the maps stage, or the import-and-export stage —
  out of the event's stage list (`StageSpec::hidden_when_setting`), so nothing links to them.
  The pages and their data stay; nothing is confirmed because nothing changes.

- **SI cards** (`cards_tied`), on by default: whether the number on a card says whose run it is.
  Off, `helpers::cards_tied` makes every card-number fallback find nobody — the finish screen,
  the rounds' results, the unclaimed-cards list, the entry import's "has been read" — so a read
  is nobody's (`UNCHOSEN`) until somebody assigns it, and every card landing asks. Reads already
  assigned keep their runner; nothing stored changes. Turning it off is confirmed with the
  number of reads only their card number placed, which lose their result until assigned.
- **Classes per round** (`several_categories`), off by default: whether one person may run
  several classes in one round. On, the finish's "whose run" dialog (`AssignReads`) offers a
  class beside the runner — their entry's, or the one the punches point to — and another class
  assigns the read to that person's entry in it, or enters them again there: a copy of the person
  (names, club, year, card, register ids) without the old entry's number, start, hire or import id.
  Nothing stored changes when it is switched.

### Round settings

`Format::round_settings` is what a round alone is asked (whether it counts, where its start times
come from) and every `per_stage` setting. Both are answered on the settings page (`StagePanel`), each
of the latter "as the competition" until the round has its own. `stage/stages/{round}/settings` holds
only the corrections made to a round on the day.

## Presets

`steel_event::presets`: named sets of settings for one schema, kept per deployment, edited by
administrators at `/super-admin/presets` (`PUT|DELETE {SUPER_ADMIN_PRESETS_PATH}/{id}`) and listed
to anybody signed in (`GET {PRESETS_PATH}`). Stored settings are narrowed by `presets::settings_of`
to what is a setting — never a `creation_only` answer, never a generated seed — and its
rounds are beside them (`stages`: name, days after the first, zero time, own answers), which is what
an event made from it starts with unless the request names its own. A deployment starts with
the templates in `presets::starting`, each written the first time a build brings it (the sentinel
lists those brought, so a deleted one does not return). A starting preset nobody has saved since (empty
`updated_at`) follows the build's version, so a rename reaches deployments that have it; one an
administrator saved is never touched.

**An organisation's own templates.** Its staff keep a competition as one from the settings page
(`SaveAsTemplate`, `POST {PRESETS_PATH}`): the settings, the stages with how many days apart they
are and what each answers for itself, and the slip — never a date, an entry or a course. `Preset::org`
says whose it is; only its members are offered it or can create from it, saving under the same name
replaces it, and its staff delete it (`DELETE {PRESET_PATH}`).

**Every event has a preset, as its base.** The built-in *empty* preset (`presets::EMPTY`, shown
as *Üres*) is only a name: never stored, never edited, fitting every format, its base being the
format's defaults. Creating an event takes `preset_id` (absent: the empty one), puts its settings
under the form's answers and records `Event::preset` (id and name, kept if the preset is later
renamed or deleted); the form makes choosing one compulsory and starts the settings at its values.
Beállítások → Sablon shows each setting that differs from its preset, with the preset's value and a
way back to it; choosing another preset re-bases the draft — every setting still on the old
preset's value moves to the new one's, changed ones stay — and saving sends `preset_id` with it.
The event keeps its own values, so editing a preset changes no event; it changes what they are
compared with. A machine serves its own presets from its own database.

## Changelog

### 0.11.0 — No competition on an old format (`v0_11_0_qualification_and_finals`, `v0_11_0_relay`,
`v0_11_0_mikrosprint`)

A qualification with finals becomes two stages of an individual competition: heats and finals are
divided categories, the times typed in are stage results, card reads filed nowhere are the
qualification's. A relay becomes one stage run by teams in legs: every member is an entry, a leg's
variants are a block of variations, legs with variants of their own have courses of their own. Both
run by themselves, like any versioned migration, and undo as one operation.

**A mikrosprint** (`v0_11_0_mikrosprint`) becomes two stages on one day with the same ids its reads
were stamped with, the second charging what the event charged. What the format did by itself is now
settings: no start times, several runs, and **stages that overlap** (`rounds_overlap`), where a
card's first run is the first stage and its second the next (`docs/READING_A_CARD.md`). Its fee
columns are the individual competition's, hidden until shown.

The three formats are out of the build, so an event still on one opens by moving — also when the
first to ask is a spectator (`GET …/public`), because mikrosprint.hu shows one.

### 0.8.6 — A preset for every event (`v0_8_6_every_event_has_a_preset`)

Every competition has a preset its settings start from and are compared with. An event from
before presets gets the empty one; none of its settings change. Any format.

### 0.8.3 — Dates on the rounds (`v0_8_3_dates_on_rounds`)

An individual competition's days now come from its rounds. The race date, "runs over several
days" and the last day are no longer settings; creating one asks only the date of the first
round. Every round with no date of its own is given the one it was already run on — the race
date plus its day number less one. Blocked when a round has no date and the event no race date.
