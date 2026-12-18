# Acting as an organisation

Every signed-in person **acts as one organisation at a time**, and what they may do on a race
through organisations comes from their role *in that one*. The choice sits with their avatar,
travels with every request, and is written into every change they make — so a race's history
says not only who changed something but as which club, in which role.

## The rule

A caller's role on a race is the greatest of:

1. **Administrator** of the deployment — everything, **while they act as the administrator**
   (`X-Steel-Acting-Org: administrator`, offered in the menu only to them) or say nothing.
   Acting as a club they are that club's member and nothing more: no administrator's powers on
   any route (`SuperAdmins::contains`), and the admin pages hide. `/api/me` reports
   `can_administer` for the menu and `super_admin` for this request. An administrator with no
   choice yet starts as the administrator — what they were before there was a choice.
2. **A role on the race itself** (`event.members`) — given to the person, so it holds whatever
   they act as. The race's creator is its owner this way; somebody invited by email is too.
3. **The organisation they act as**, if it has a grant on the race (`OrgGrant`) and their role
   in it reaches the grant's minimum. **Other organisations they belong to do not count.**
4. **Viewer**, on a public race.

Before this, (3) took every organisation the person belonged to. A member of two clubs is now
one of them at a time, on purpose: what they did is attributable to one club and one role.

## Where the choice lives

- **The page says it on every request**: `X-Steel-Acting-Org: {org id}`. The browser always sends
  one once the person belongs to any organisation; the server checks they belong to it (a header
  naming an organisation they are not in is ignored, not trusted).
- **The account remembers it** (`GET`/`PUT {ME_PATH}/acting-org`), so a new tab, another device or
  the next visit starts as the same club. With nothing chosen and one membership, that one.
- **A request that does not say** — a machine's own sync loop, an API key, the MCP endpoint —
  keeps every role its person holds, as before, and is recorded as their remembered choice. These
  are not people pressing buttons in the name of a club; narrowing them would only break a laptop
  syncing a race granted to the other club.
- **A change forgets what was seen** (`useForgetOnActingChange`, `api/acting.ts`): every query is
  reset, not invalidated — an invalidated one keeps its data on screen while it asks, and keeps
  it when the answer is a refusal — and every race's kept copy (`api/eventSync.ts`) starts again
  from no cursors, since a delta would leave what the old role could read. Another tab follows
  through the `storage` event. A race the new choice cannot open says so, with the bar still up.
- **Somebody in no organisation** acts as nobody: their own roles on races only. The menu offers
  to create or join one.

Resolved once per request in the sign-in extractor (`acting.rs`), carried on the verified claims,
and read from there by the access rule (`access::Caller`) and the history (`audit::Actor`) — so no
route has to remember it.

## Offline, and the machine that hosts a race

- **A machine with no cloud at all** (`docs/OFFLINE_TAKEOVER.md`): its own keyboard may do
  anything, as before. Nothing it does uploads on its own, so nothing is decided on its word.
- **A machine hosting a race** (it holds the lease) keeps, for that race only, **the members of
  the granting organisations who qualify**: those whose role reaches a grant's minimum. Fetched
  from the cloud (`GET {EVENTS_PATH}/{id}/org-roles`, managers of the race) with the race's
  members, and refreshed with them. **The cloud sends nobody else**: a club's ordinary members on a
  race that grants only to staff are not the host's business, and are never written to a laptop
  in a field. Dropped when the machine stops hosting.
- So a helper at the venue, on the host's network with no internet, still acts as their club in
  their role.

## The history

- Every change records `acting_org` and `acting_org_role` beside the actor; the race's history
  shows "Kovács Anna · Dornyay SE (staff)".
- **An organisation's activity**: one line per act done while acting as it — who, in which role,
  on which race, what (the operation's label) — for the organisation's admins, kept 90 days.
  Administrative acts on the organisation itself (members, roles, details) are lines too.

## People and organisations

- **A person**: first and last name, a **nickname** — `LastnameFirstname` until they change it —
  with a three-digit tag that tells two of the same apart (`#000` for the first, a free random
  one after), their **SI cards**, and a **picture**: uploaded, else their Gravatar (fetched by
  the server, so a visitor's browser never contacts Gravatar), else initials.
- **An organisation**: its owners and admins edit its name, description, website and logo.
- **Organisers are names, grants are access.** A race names the clubs putting it on
  (`Event::organisers`, several, set at creation and in its competition settings); that is what
  its pages, a club's list of competitions and the search by club go by. Who may do what is
  `org_grants`, on the race's access tab, and naming an organiser changes none of it — except
  at creation, where each named club the creator belongs to is also seated, as one always was.
  A race from before organisers could be named is organised by its granting clubs.
- **Its short name** — three to five letters or digits, upper case, unique (`BSTK`) — is required
  when creating one and editable by its admins; it is what the account button and a race's
  history show, where the name does not fit. One created before short names existed was given
  its initials at the next start-up (`OrgStore::backfill_short_names`), a number replacing the
  last letters where two would clash.
- Pictures are small (resized in the browser, at most 256 KB) and kept in the database.

## Plan

1. Profiles: names, nickname and tag, SI cards, picture with Gravatar fallback; organisations'
   details and logo. (`profile.rs`, `avatars.rs`, org settings.)
2. Acting organisation: the store, the header, resolution in the extractor, the access rule.
3. The avatar area: name and organisation, the menu around both, switching organisation; the
   API client sends the header; creating a race grants it to the acting organisation.
4. History: acting organisation on changes, in the history screens; the organisation activity log.
5. The host's cache of qualifying members, the cloud route behind it, and its removal.
6. Privacy notice, docs, tests throughout.

## Organisations that test

An administrator may mark an organisation as testers (`steel_event/src/testers.rs`, the switch on
the organisation's settings page, `PUT /api/super-admin/organisations/{id}/testers`). Races its
members own, and races it organises or holds a grant on, are then listed for its members alone:
not in the public directory, the signed-in list, an organisation's or a person's public page, or
the sitemap, and their pages say `noindex`. Visibility, passwords and links are untouched. The
organisation itself leaves the public list of organisations. Worked out when a list is built, so
marking hides what was made before and unmarking shows it again; nobody but an administrator is
told. A race of theirs made after the mark goes to the bin seven days after its last change
(`testers::sweep`, hourly, steel_online only); one from before the mark is hidden, never deleted. Made for the store reviewers and testers who try the production system with their own account.
