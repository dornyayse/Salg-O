//! The slip a finish prints when a card is read.
//!
//! One template per **event type** — the schema an organiser picks when creating an event,
//! `single_race` or `mikrosprint` — for the whole deployment: what a competition prints when
//! it has no slip of its own. A preset may carry its own slip and a competition starts with its
//! preset's, edits it as its own and carries it on the event (`event::SlipTemplate`) — see
//! `docs/PRINT_TEMPLATES.md`, *Whose slip it is*.
//!
//! # Who may do what
//!
//! **Reading is for anybody signed in.** Whoever is at the finish has to be able to print,
//! and they are usually the person with the fewest rights on the event.
//!
//! **Writing is for a global administrator.** It is deployment-wide HTML: one careless save
//! changes the paper handed out at every race on this server. That is the same authority as
//! the rest of the super-admin surface and it belongs there.
//!
//! # Why the body is HTML
//!
//! Because a printed slip is a layout — two columns of splits, a club's name across the
//! top, a cut line — and the alternative on offer was a fixed shape with the words filled
//! in, which is a shape somebody's printer or club is always slightly wrong for.
//!
//! It is rendered in the browser, into an iframe with **no `allow-scripts`**, so the
//! template cannot run anything however it is written. It is written by an administrator,
//! read by staff, and printed on paper; the sandbox is there so that chain never has to be
//! the thing keeping it safe.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use steel_core::Core;

use crate::audit::Actor;

/// Global namespace holding one template per event schema.
///
/// Not event-scoped, so it is not in any event's audit trail and does not travel in an
/// export: a template belongs to the deployment, and a race imported onto another server
/// should print on *that* server's paper.
pub const NAMESPACE: &str = "print_templates";

/// One event type's slip.
///
/// **Two representations of one thing, and the older one is the wire's floor.** A slip is a
/// document now (`docs/PRINT_TEMPLATES.md`), and saving one writes the document *and* the
/// HTML its editor compiled from it. Without that second copy a steel_app on an older build
/// fetches a template it cannot render and a race prints nothing; with it, the old client
/// reads `html` exactly as before and gets the right paper.
///
/// The server stores both and interprets neither.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrintTemplate {
    /// The schema this is the slip for — `single_race`, `mikrosprint`, …
    pub schema_id: String,
    /// The body, as HTML with `{{placeholders}}`. See `steel_ui/src/print/render.ts` for
    /// what a placeholder may be.
    pub html: String,
    /// The document `html` was compiled from, where one was. Absent on a template somebody
    /// wrote as HTML by hand, which is never converted — see the module's own docs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc: Option<serde_json::Value>,
    /// Whether somebody has saved this, or it is still the built-in default. Derived from
    /// whether there is a stored copy at all, so it is never out of step with one.
    #[serde(default)]
    pub customised: bool,
    /// RFC3339, from the change tracker's clock.
    #[serde(default)]
    pub updated_at: String,
}

/// What a deployment prints before anybody has said otherwise, **for a client that cannot
/// read a document** — the built-in default itself is `DEFAULT_DOC` in
/// `steel_ui/src/print/doc.ts`, because compiling one is the frontend's job.
///
/// Deliberately plain and deliberately universal: every field it names exists for every
/// format, so it produces a usable slip for an event type nobody has customised. A club
/// that wants its own paper edits it; a club that does not still gets splits on a page.
///
/// **It names a width on purpose, both ways round.** `width: auto` loses the last centimetre:
/// with `@page { margin: 0 }` the page box is the whole 58mm roll while the head images only the
/// left ~50mm. Dropping the margin rule does size the page box to the printable area and costs
/// far more — a browser printing with margins prints its own header and footer, and that footer
/// lands at the bottom of a 297mm form, so **every slip feeds a third of a metre of paper**
/// (measured, POS-5805DD).
///
/// **47mm of a 58mm roll.** Measured against a ruler: the head starts ~4mm in and stops just
/// short of 48mm, leaving ~6mm at the right — the hardware's gaps, not this stylesheet's. The
/// Windows driver reports the same printable area (47.92mm), so trust it: going wider does not
/// reach further, it silently loses the right of every line. 47 rather than 48 leaves the times a
/// gap instead of the last dot the head can place. **A club on 80mm paper changes this one number
/// to 71mm**; every column below is a percentage.
///
/// Two smaller traps. Everything is **black** — a thermal head is one bit deep, so `#444` is not
/// a lighter grey at 203dpi but a dither pattern, and at 9px that is a smudge; hierarchy is size
/// and weight only. And `overflow-wrap: anywhere`, because a club name or a results URL has no
/// spaces to break at and prints off the side of the paper instead of wrapping.
pub const DEFAULT_HTML: &str = r#"<style>
  /* Zero, so the browser prints no header or footer of its own — and so the slip is as
     long as the slip, instead of feeding a whole 297mm form to reach a footer. */
  @page { margin: 0; }

  * { box-sizing: border-box; }

  body {
    /* A millimetre inside the head's reach on a 58mm roll, so the last column ends with a
       visible gap rather than against the edge of what can be printed. On 80mm paper,
       change this to 71mm. */
    width: 47mm;
    margin: 0;
    /* No side padding: the head's own unprintable edge is the margin, and adding another
       inside it only narrows the columns. The bottom keeps a couple of millimetres so the
       last line is not flush against the tear. */
    padding: 0 0 2mm;
    font: 11px/1.35 "Segoe UI", Arial, sans-serif;
    color: #000;
    overflow-wrap: anywhere;
  }

  h1 { font-size: 12px; margin: 0; }
  .date { font-size: 10px; margin-bottom: 3px; }
  /* The round, where the format has more than one. Bold and empty-when-empty: a runner
     holding two slips from the same day tells them apart by this line and nothing else. */
  .round:not(:empty) { font-size: 11px; font-weight: bold; margin-bottom: 3px; }

  .who { font-size: 15px; font-weight: bold; line-height: 1.2; margin: 4px 0 0; }
  .club { font-size: 10px; }
  .class { font-size: 11px; font-weight: bold; }

  /* The two numbers somebody actually holds the paper up to read. */
  .verdict {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    margin: 3px 0;
    padding: 2px 0;
    border-top: 1px solid #000;
    border-bottom: 1px solid #000;
    font-size: 17px;
    font-weight: bold;
  }

  table { width: 100%; border-collapse: collapse; font-size: 11px; }
  th { font-size: 9px; font-weight: normal; border-bottom: 1px solid #000; }
  td, th { padding: 1px 0; }
  /* Percentages, so the columns keep their proportions whatever the width above is and a
     three-digit control does not shove the times about. The two times are right-aligned
     against each other, which is what makes a column of them scannable. */
  .c-order { width: 13%; text-align: left; font-weight: bold; }
  .c-control { width: 21%; text-align: left; }
  .c-split { width: 33%; text-align: right; }
  .c-elapsed { width: 33%; text-align: right; }

  .foot { margin-top: 4px; padding-top: 2px; border-top: 1px solid #000; font-size: 9px; }

  /* 24mm on any roll: enough for a phone at 203dpi, and it fits the narrow one. There is
     nothing to gain from a bigger square on wider paper. */
  .qr { margin-top: 4px; text-align: center; }
  .qr img { width: 24mm; height: 24mm; }
  .qr div { font-size: 8px; line-height: 1.2; }
</style>

<h1>{{event.name}}</h1>
<div class="date">{{event.date}}</div>
<!-- Which run of the day this was, on the formats that have more than one. Empty and
     invisible on the rest, which is why it needs no condition: the language has none, and
     a blank line here costs a millimetre of paper on a race that has one round. -->
<div class="round">{{stage.name}}</div>

<p class="who">{{competitor.name}}</p>
<div class="club">{{competitor.club}}</div>
<div class="class">{{class.name}}</div>

<div class="verdict"><span>{{result.place}}</span><span>{{result.time}}</span></div>
<div class="class">{{result.status}}</div>

<table>
  <thead>
    <tr>
      <th class="c-order">#</th>
      <th class="c-control">Control</th>
      <th class="c-split">Leg</th>
      <th class="c-elapsed">Time</th>
    </tr>
  </thead>
  <tbody>
    {{#each splits}}
    <tr>
      <td class="c-order">{{order}}</td>
      <td class="c-control">{{control}}</td>
      <td class="c-split">{{split}}</td>
      <td class="c-elapsed">{{elapsed}}</td>
    </tr>
    {{/each}}
  </tbody>
</table>

<div class="foot">
  {{started_at}} &rarr; {{finished_at}}<br>
  Card {{card}} &middot; {{printed_at}}
</div>

<!-- The code is drawn before the slip is rendered and arrives as an image, because the
     frame this prints in runs no scripts. Both lines disappear on their own when there is
     nothing to point at — a race that is not published has no public page to send anybody
     to, and an empty box on a till roll is worse than no box. -->
{{#each qr}}
<div class="qr">
  <img src="{{image}}" alt="">
  <div>{{caption}}</div>
</div>
{{/each}}
"#;

/// Reading and writing the templates.
pub struct PrintTemplateStore {
    core: Core,
}

impl PrintTemplateStore {
    pub fn new(core: Core) -> Self {
        Self { core }
    }

    /// The template for one event type, or the built-in default.
    ///
    /// Never `None`: a finish asking for a slip should get one. "Nobody has customised
    /// this" and "there is nothing to print" are different states and only the first can
    /// happen here.
    pub async fn get(&self, schema_id: &str) -> Result<PrintTemplate> {
        if let Some(held) = self.core.get::<PrintTemplate>(NAMESPACE, schema_id).await? {
            return Ok(PrintTemplate { customised: true, ..held });
        }
        Ok(PrintTemplate {
            schema_id: schema_id.to_owned(),
            html: DEFAULT_HTML.to_owned(),
            doc: None,
            customised: false,
            updated_at: String::new(),
        })
    }

    /// Every template somebody has actually saved. The defaults are not in here.
    pub async fn stored(&self) -> Result<Vec<PrintTemplate>> {
        let pairs = self.core.get_by_prefix::<PrintTemplate>(NAMESPACE, "", "$").await?;
        Ok(pairs.into_iter().map(|(_, template)| template).collect())
    }

    /// Saves one. Tracked, because "who changed the paper" is a real question.
    pub async fn save(
        &self,
        schema_id: &str,
        html: &str,
        doc: Option<serde_json::Value>,
        actor: &Actor,
    ) -> Result<PrintTemplate> {
        let template = PrintTemplate {
            schema_id: schema_id.to_owned(),
            html: html.to_owned(),
            doc,
            customised: true,
            updated_at: chrono::Utc::now().to_rfc3339(),
        };
        self.core
            .set(NAMESPACE, schema_id, &template, actor.context("save_print_template"))
            .await?;
        Ok(template)
    }

    /// Forgets one, which puts that event type back on the built-in default.
    pub async fn reset(&self, schema_id: &str, actor: &Actor) -> Result<()> {
        self.core
            .delete(NAMESPACE, schema_id, actor.context("reset_print_template"))
            .await
    }
}
