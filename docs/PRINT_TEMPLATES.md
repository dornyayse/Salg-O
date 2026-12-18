# A slip's layout, and the editor that draws it

What a print template *is*, and why it stops being a string of HTML.

[PRINTING.md](PRINTING.md) is the other half: the hardware, how bytes reach a printer, and
what the field taught us. Nothing here repeats it. This file is the **representation** —
the document a club edits, the two things it compiles to, and the editor that draws it
without anybody typing a tag.

## The constraint everything else follows from

**One layout, two printers, and only one of them can read HTML.**

```
SlipData ──┬── the template → HTML → the browser's print dialog
           └── escpos.ts   → bytes → a thermal printer steel drives itself
```

That second path is not a fallback. On Android it is the **only** path that puts anything on
paper — the WebView does not implement `window.print()`, it returns cleanly and does nothing
— and a receipt printer is not a page device. And today it does not read the template at
all: its layout is written out longhand in `steel_ui/src/print/escpos.ts`. So a club edits
its slip in the settings page, and the finish tent prints something else. Nobody has
complained yet because nobody has customised a slip and then printed thermally, which is
luck rather than design.

You cannot derive 32 monospace columns from arbitrary HTML and CSS. So the template stops
being HTML and becomes a **document with declared structure**, and the two paths become two
compilers over it. That is the same shape the slip already has one level down — two
renderers over one `SlipData`, which was fields rather than markup — carried one level up.

## What was rejected

**An MJML-like XML DSL.** MJML exists because thirty email clients disagree about tables.
There is one engine here. A text DSL buys a parser *and* a serializer, and the editor would
round-trip every save through them, reformatting whatever a human wrote. All of MJML's cost,
none of its reason.

**A WYSIWYG over the raw HTML** (`contenteditable`, `designMode`). The round trip destroys
the hand-written CSS and the comments in it; sanitising becomes a question the
`no allow-scripts` sandbox currently makes moot; and the thermal path stays stranded, which
is the thing this is for.

## The document

`steel_ui/src/print/doc.ts`. JSON, and the server keeps storing it without interpreting it.

```ts
interface SlipDoc {
  paper: PaperId;      // "58mm" | "80mm"
  blocks: Block[];
}
```

### Paper is a field, not a comment

Today the width is `width: 47mm` in a stylesheet with a comment telling a club on 80mm paper
to change that one number. It becomes the document's first field, read by **both** compilers
and by the editor's preview frame — which is what makes the preview true scale rather than
roughly narrow.

| `PaperId` | Roll | Printable | Columns (font A) | QR |
|---|---|---|---|---|
| `58mm` | 58 mm | 47 mm | 32 | 24 mm |
| `80mm` | 80 mm | 71 mm | 48 | 24 mm |

The printable widths are measured, not derived; see `PRINTING.md` and the header of
`print_template.rs` for what going wider costs. The QR square does not grow with the paper —
24 mm is enough for a phone at 203 dpi and there is nothing to gain from more.

### Blocks

A closed set. Each one has to mean something on 47 mm of paper *and* in 32 characters, which
is the test for admitting a new one.

```ts
type Block =
  | { t: "text";   parts: Inline[]; size: Size; weight: Weight; align: Align }
  | { t: "row";    items: { block: Block; grow: number; align: Align }[] }
  | { t: "splits"; columns: SplitColumn[]; header: boolean }
  | { t: "qr";     caption: boolean; size?: number; layout?: "below" | "beside"; text?: string }
  | { t: "rule" }
  | { t: "space";  mm: number }
  | { t: "html";   html: string }

type Inline = { text: string } | { field: FieldPath };
```

`FieldPath` is the paths off `SlipData` — `competitor.name`, `result.time` — and it is a
union type, so a field the editor offers is a field that exists. The `{{a.b}}` string
language survives only inside an `html` block.

**There is no stylesheet, and no colour.** The HTML compiler emits its own, derived from the
paper and the blocks. A document that could carry free CSS could not be drawn faithfully by an editor and
could not be compiled to bytes, which is the whole point.

### Size is named, because a thermal printer has three of them

| `Size` | HTML | ESC/POS |
|---|---|---|
| `small` | 9px | normal — there is nothing smaller |
| `normal` | 11px | normal |
| `medium` | 12px | normal |
| `large` | 15px | bold |
| `huge` | 17px | `ESC ! 0x30`, double width and height |

Nobody types a pixel value. A document that said `13px` would have to be rounded to one of
two thermal sizes by a rule nobody could see, and the club would discover the rounding on
paper. Weight is `normal` or `bold`, and **colour is not a property at all** — a thermal
head is one bit deep, so `#444` at 203 dpi is a dither pattern rather than a lighter grey,
and at 9px that is a smudge.

### The flex, and what it means in 32 characters

`row` is the answer to "put these side by side", and it is declared rather than written as
CSS so that the printer can lay out the same row:

| | HTML | ESC/POS |
|---|---|---|
| the row | `display: flex` | one line of text |
| a cell | `flex: 0 1 auto` — what it needs | its text's own length |
| the last cell | `margin-left: auto` | the leftover characters, as leading spaces |
| `align` | `text-align` | padding inside the cell's own width |
| too much | wraps | the longest cell gives way first |

**A row has no weights, and that is a correction.** Each cell was given a share of the line,
which the printer could honour and CSS could not: there is no way to say "take your share
only if you want it", so the browser sized every cell at its share and wrapped a two-word
label onto two lines while the printer had room for it on one. Cells now take what they need
and the leftover goes in front of the last one, which is what puts the number against the
edge of the paper on both.

**Truncation has a direction.** Where the cells do not all fit, the longest gives way first,
a left-aligned cell loses its tail and a right-aligned one loses its head: the right of a row
is a number and half a number is a wrong number, while half a name is still recognisable.
This is `twoColumns` in `escpos.ts` generalised. It is also the one place the two compilers
must differ — paper wraps, a print head has nowhere to wrap to.

**Proportions belong to `splits`, which is a grid.** Its columns have to line up down the
roll, so they take their shares and keep them: percentages in the browser, characters on the
roll, one `shares()` call each.

`splits` is the same arithmetic over the one list a slip has, declared as columns rather than
looped over: HTML gets a `<table>` with percentage widths, ESC/POS gets padded columns, and
the proportions are one set of numbers. Every real template does exactly this with
`{{#each splits}}`; declaring it is what lets the second compiler exist.

`qr` disappears on its own when there is nothing to point at — a private race has no public
page, and an empty square on a till roll is worse than no square. On the thermal path it is
`GS ( k`, which is a **gain**: the ESC/POS slip had no code on it at all before there were
documents. The two paths get there differently and this is the one block where that shows:
the browser is handed a square somebody else drew, because the frame it prints in runs no
scripts, while the printer is handed the **address** and draws the code itself. So the card
read carries both — `image` for one, `link` for the other, `caption` for the line under it.

The module is five printer dots, about 0.62mm at 203dpi, so the short address a slip carries
comes out around 28mm. **The printed size follows the address**, because the number of
modules does; that is why the link is the short `/r/{event}/{competitor}` form. A printer
with no QR support answers none of the commands and prints nothing, which is the other reason
the address is printed underneath: a slip whose square did not come out still says where to
go.

**Size, layout and words are the block's own.** `size` is the square's side in millimetres
(12–30; absent is the paper's 24), turned into dots per module for the address it carries —
never under two, so a small square stays scannable by growing a little rather than not at all.
`text` is a line or two of the template's own ("Eredményeid:"), printed with the address.
`layout: "beside"` puts both to the right of the square, which is the one arrangement the
printer's own `GS ( k` cannot do: nothing shares a line with it. So beside, the thermal path
draws the code itself (`print/qrBits.ts`) and sends it as **24-dot image strips** (`ESC *`, mode
33), one per line, with the line spacing set to 24 dots so the strips meet and the words printed
after each strip on the same line; the demo printer reads the strips back from the bytes.
`check:print-template` stacks the strips and decodes them with jsQR, so a strip that came out
wrong is a failing check rather than a slip nobody's phone reads.

### The escape hatch, and what it costs

`{ t: "html" }` is verbatim HTML with `{{placeholders}}`, for the club that wants something
this document has no block for. The thermal compiler **skips it**, and the editor says so on
the block rather than in a manual. That is the honest trade: an escape hatch that silently
printed nothing at a finish tent would be worse than not having one.

## Two compilers, and the rule about them

`docToHtml(doc, data)` and `docToEscPos(doc, data, labels)`. Pure functions, no React, no
message catalogue — `escpos.ts` is already imported by a bare-node check script and that
stays true.

**Neither compiler may know something the other does not.** Every choice that shows on paper
— a proportion, a truncation, a size — is a property of a block, decided once in `doc.ts`.
The moment one compiler has a rule of its own, the preview stops predicting the paper, and a
preview that does not predict the paper is worse than no preview.

## Storing it, and the client that has not updated

`PrintTemplate` gains `doc`, and **keeps `html`**:

```rust
pub struct PrintTemplate {
    pub schema_id: String,
    pub html: String,                        // still the wire's lowest common denominator
    pub doc: Option<serde_json::Value>,      // the source of truth when it is there
    pub updated_at: String,
}
```

Saving a document writes **both** — the doc, and the HTML the editor compiled from it.
Without that, a steel_app on an older build fetches a template it cannot render and a race
prints nothing; with it, the old client reads `html` exactly as before and gets the right
paper. New clients prefer `doc`, because that is what the thermal compiler and the editor
need.

That copy is a **template**, not a rendered slip — `docToHtmlTemplate`, with `{{placeholders}}`
and the `{{#each}}` loops the old renderer needs. Compiling the filled-in slip instead would
store one card read's numbers and print them for everybody, which is a bug with no symptom
until somebody looks at the paper. It agrees with the document's own compiler character for
character, on a read with something in every field; where a field is empty it does not,
because the old renderer has no conditionals and prints the row the document would have taken
away. That is the price, and it is paid on the machine nobody has updated.

The redundancy is deliberate and one-directional: on a `doc` template the editor owns the
HTML, and hand-editing it would be overwritten on the next save. The editor says that.

**Templates already customised as HTML are never converted.** HTML → doc is lossy, and a
migration that ran by itself would change the paper handed out at every race on a server
without anybody asking for it. Those keep the existing renderer and the existing textarea;
the editor offers a fresh document, and taking it is a decision somebody makes.

## The editor

Three panes, no canvas.

| Pane | What it is |
|---|---|
| Outline | the blocks in order. Add, remove, reorder. Drag is **reorder only** |
| Inspector | the selected block's properties, and nothing else's |
| Preview | the paper, at its true millimetre width, on either printer |

**Not a free-form drag canvas.** A 47 mm roll is one column of unknown length: there is no
second dimension to drag in, and a slip's length is however many splits the runner punched.
Absolute positions would be a promise the paper cannot keep.

**The preview has two tabs, and this is the point of the whole exercise**: *Paper*, the HTML
compiler in the same sandboxed frame the printer uses, and *Thermal*, the ESC/POS compiler's
own lines rendered back as monospace text at the paper's column count. An administrator sees
both papers before saving, which is a thing nobody has ever been able to do here.

Beside them is one switch: **a card read with nothing on it** — no round, no club, no place,
no splits, no code. What disappears is as much of a layout decision as what appears, and it
is the half nobody previews. It is also where `visibleBlocks()` earns its keep: an empty
section takes its dividing lines with it, so a mispunch does not print two rules stacked
where the grid would have been.

## Whose slip it is

Three places, the way a competition's settings work (`EVENT_VERSIONS.md`): a base, and the
competition's own copy of it.

| Where | Who edits | What it is |
|---|---|---|
| The format's template, per schema | a global administrator, *Print templates* | what prints when nothing below has one |
| A preset's `print_template` | a global administrator, *Presets* | what a competition made from it starts with; none, the format's |
| The event's `print_template` | the competition's managers, its *Print template* page | what it prints |
| An organisation's, per schema | the organisation's administrators, its *Printers & slips* page | what its members print where the competition has none |
| A user's, per schema | the user, *Profile → Printing* | what they print where neither the competition nor their organisation has one |

**The competition carries its slip** (`Event::print_template`, a `SlipTemplate`: the document
and its HTML, or HTML alone), copied from its preset when it is made. Not looked up from the
preset at print time: the machine running a race prints from its own copy of the event and
holds none of the cloud's presets, so a slip that lived only on the preset would print the
built-in one at the finish. The printer (`useSlipPrinter`) takes the event's slip first and
fetches the format's only where there is none.

Editing a preset's slip changes no competition; it changes what a new one starts with and what
the page compares against ("Use the preset's slip"). Changing a competition's preset moves a slip
still exactly as the old preset had it to the new one's, and leaves an edited one alone.
`PUT {EVENTS_PATH}/{id}/print-template` (managers, where the event may be written, since the
event document is not replicated) sets it; `null` puts the competition on the format's template.
**The order at the finish is competition, organisation, user, deployment.** The organisation is
the one the person printing chose under *Profile → Printing* (`active_org`), so a club's paper
follows its members to any race, and someone in two clubs says which one they print for. The two
middle levels live in the cloud (`steel_event::printing`, `GET/PUT /api/me/printing`,
`{ORGS_PATH}/{id}/printing`, steel_online only), are fetched by the event's printer pill and the
printer card (`api/printing.ts`), and kept on the device, so a venue offline prints with the last
copy; `printerProfileMatch.levelSlipFor` is the lookup `useSlipPrinter` makes between the
competition's slip and the format's. "Make our own" starts a level's slip from the deployment's.
All of them are drawn by one editor, `SlipTemplateEditor` (`LevelSlipsEditor` for a level's).

## Checks

- `npm run check:print-template` — extended: a document through both compilers, with the
  cases that go wrong quietly. The property worth pinning is that a `row`'s proportions and a
  `splits` column's proportions come out the same on both.
- `npm run check:escpos` — unchanged. It holds the CP852 table, which is about bytes rather
  than layout.

## Deliberately not in it

- **Conditionals and expressions.** A slip is a fixed shape with somebody's numbers in it.
  Everything that looks like it needs a condition is decided in `useSlipPrinter` and arrives
  as an empty string, which takes no room and needs no thought — `result.headline` is the
  worked example, and `renders()` in `doc.ts` is what an empty string then does.

  A block that **names fields and whose fields are all empty is not printed**; a block of
  typed text always is. So the round disappears on a race with one run each and the
  penalties row disappears where nothing was charged, without either being written down as a
  condition. A row is judged whole rather than cell by cell, because dropping one cell would
  change what the rest lines up with.
- **A4 result sheets.** `formats/PrintableSheet.tsx` is a React component and templating it
  is a separate job; the block model is shaped so it could later, which is not the same as
  saying it will.
- **A logo block.** Still open, and still blocked on the same question as in `PRINTING.md`:
  whether the event supplies a PNG that steel dithers or a pre-made monochrome bitmap.
