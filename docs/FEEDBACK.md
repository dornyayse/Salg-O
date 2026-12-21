# Bug reports and feature requests

A report is written in a form, lands in the tracker where only the team sees it, and becomes
public only when somebody on the team approves it — by writing the public ticket themselves.
A rejected one is never public.

| Step | Where | What |
|---|---|---|
| Written | the dialog, or `/support/report` (`steel_ui/src/components/ReportForm.tsx`) | bug or request, a title, a description, up to three screenshots, an email address if an answer is wanted. The page adds the version, the environment and the browser. |
| Filed | `POST /api/feedback` (`steel_event/src/feedback.rs`) | a ticket in YouTrack, visible to the team group only, `Report: Submitted` |
| Read | YouTrack | somebody on the team opens it |
| Approved | YouTrack | they write the public title and description and set `Report: Approved`; the rule opens the ticket |
| Rejected | YouTrack | `Report: Rejected`; the rule keeps it the team's for good |

The way there is a button in the application's bar and in a race's, on every page
(`components/ReportProblemButton.tsx`; a row in the menu on a phone inside a race). It opens
the form **in a dialog over the page it is about**, so the screen with the problem on it is
still there to look at, and the form is told which page that was. The dialog expands to the
form's own page, `/support/report`. What has been written goes with it, and survives the
dialog being closed by mistake (`components/ReportForm.tsx`, a draft kept in memory until the
report is sent or the page reloaded).

## The reporter's words are never the ticket

A ticket's history is as public as the ticket: a guest reading an approved one can see every
title and description it ever had. So what the reporter wrote is **not** put there and then
edited. The ticket is made with placeholders (`PLACEHOLDER_SUMMARY`, `PLACEHOLDER_DESCRIPTION`),
and the report itself — title, description, who sent it, their email, where they were, the
screenshots — goes into **a comment only the team sees**, each screenshot restricted as well.
The email is also a field of the ticket (`Reporter email`), a private one.

Their words are in a plain-text fence in that comment, so a mention typed into a report
notifies nobody and a link is not made to look like something else.

Checked against the real tracker (2026-12-21), as a guest: a submitted ticket answers 404 and
is in no list or search; an approved one shows the approver's title and description, a history
of placeholder → public text, and no comment, attachment or email.

## The rule in YouTrack

`youtrack/salg-o-reports/` is a YouTrack workflow, attached to the project. For a ticket that
has a `Report` value:

- **Submitted or Rejected** — visible to the team group and nobody else, **whatever anybody
  sets**: opened by hand, it is closed again in the same change.
- **Approved** — refused while the title still begins with the placeholder or the description
  still is it; otherwise opened to everybody. Set back to Submitted, it is the team's again.

The placeholders are written twice, in `feedback.rs` and in `report-visibility.js`: change both
or neither. To change the rule: edit the file, zip the folder's three files, and
`POST /api/admin/workflows/import` (`-F file=@…zip`) with an administrator's token.

What was set up on the tracker, by hand of the API, once: the fields `Report` (Submitted,
Approved, Rejected; empty on a ticket that is not a report), `Reporter email` (text, private)
and `Type`, attached to the project; and the workflow, attached to the project.

## Who may send, and how many

Anybody, signed in or not; a report from an account says which (`Sent from an account`), one
from nobody says that. Per hour: five from one address with nobody signed in, twenty from one
account, a hundred and twenty from everybody together (`feedback.rs`, counted in memory, so
per server). A box no person sees (`website`) catches a program that fills in every box: it is
answered as if it had worked, and nothing is filed. A screenshot is a PNG, JPEG or WebP of
2 MB at most, and is checked to be what it says.

## Where the route is

On steel_online only, and only where `YOUTRACK_URL` and `YOUTRACK_TOKEN` are set
(`Tracker::from_env`; `YOUTRACK_PROJECT` defaults to `SALG`, and a report is visible to that
project's own team).
The token writes to the tracker, so — like the service-account key — it is the cloud's alone:
a page served by a machine posts to the deployment's address (`api/feedback.ts`, `cloudBase`),
and a deployment with no tracker has no route, which the form finds out by asking
(`GET /api/feedback`) and then offers the email address instead.

**The token is not an administrator's.** It is that of an account made for this
(`report-form`), an ordinary member of the project's team: it can see the project and its
team, make an issue, comment, attach, set visibility and take away an issue it half-made —
and nothing else. The server asks the tracker nothing an ordinary member may not ask; the
group's id is read off the project rather than from the list of groups, which only an
administrator may read.
