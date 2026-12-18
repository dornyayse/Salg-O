// Renders the printable sheet to a static HTML file, so its layout can be *looked at*
// rather than inferred from the fact that it compiled.
//
// The sheet is a pure component over `public_view` data (see `PrintableSheet.tsx`), which
// is what makes this possible without a server, a session or a race. Sample data below is
// shaped exactly like a mikrosprint's: several classes, a mispunch, a runner still out, a
// dead heat, and a class with nobody in it.
//
// `node scripts/render-printable.mjs [outfile] [a3|a4|a5]`
import { writeFileSync } from "node:fs";
import { createServer } from "vite";

const out = process.argv[2] ?? "printable-preview.html";
/** Which paper to preview: `node scripts/render-printable.mjs out.html a5`. */
const PAPER = process.argv[3] ?? "a4";
const vite = await createServer({ server: { middlewareMode: true }, appType: "custom" });
const { PrintableSheet, sheetCss } = await vite.ssrLoadModule("/src/formats/PrintableSheet.tsx");
const { renderToStaticMarkup } = await import("react-dom/server");
const React = (await import("react")).default;

const labels = {
  place: "Place", name: "Name", club: "Club", start: "Start",
  time: "Time", behind: "Behind", total: "Total", legs: "Splits", penalty: "Penalty", finishLeg: "Finish", part: (n) => n,
  nobody: "Nobody has finished yet.",
  noSplits: "No splits recorded.",
};

const legs = (offsets, codes) =>
  offsets.map((seconds, i) => ({
    control: codes[i], order: i + 1, seconds,
    split_seconds: i === 0 ? seconds : seconds - offsets[i - 1],
  }));

const CODES = Array.from({ length: 20 }, (_, i) => String(31 + i));
const row = (place, name, club, total, offsets, status, start) => ({
  competitor_id: name, place, name, club, status: status ?? "OK",
  time_seconds: status && status !== "OK" ? null : total,
  diff_seconds: place && place > 1 ? total - 302 : null,
  start_time: start ?? null,
  splits: offsets ? legs(offsets, CODES) : [],
});

const classes = [
  { id: "c1", name: "Férfi 21", rows: [
      row(1, "Balogh Katalin", "Dornyay SE", 302, Array.from({length:20},(_,i)=>19+i*15), "OK", 59300),
      row(2, "Demeter Gyömbér", "Salgótarjáni TC", 331, Array.from({length:20},(_,i)=>22+i*16), "OK", 59360),
      row(3, "Kovács Béla", "", 458, Array.from({length:20},(_,i)=>40+i*22), "OK", 59420),
      row(null, "Nagy Ágnes", "Dornyay SE", null, [25, 55, 80], "MP", 59480),
      row(null, "Tóth Zsolt", "Nógrád SE", null, null, "RUNNING", 59540),
  ] },
  { id: "c2", name: "Női 21", rows: [
      row(1, "Szabó Eszter", "Salgótarjáni TC", 349, [24, 50, 71, 95, 124, 141, 168, 196], "OK", 59600),
      row(1, "Varga Nóra", "Dornyay SE", 349, [23, 51, 70, 96, 123, 142, 167, 196], "OK", 59660),
      row(3, "Fekete Júlia", "", 512, [30, 66, 92, 128, 166, 200, 245, 290], "OK", 59720),
  ] },
  { id: "c3", name: "Ifjúsági", rows: [] },
];

const heading = {
  event: "Mikrosprint Kupa 2026",
  stage: "Qualification",
  date: "2026-08-19",
};

// Splits default to landscape, exactly as the page does.
const page = (splits) =>
  renderToStaticMarkup(
    React.createElement(PrintableSheet, {
      heading: { ...heading, stage: heading.stage + (splits ? " — splits" : "") },
      classes,
      splits,
      labels,
      paper: PAPER,
      orientation: splits ? "landscape" : "portrait",
    }),
  );

writeFileSync(
  out,
  `<!doctype html><html lang="en"><head><meta charset="utf-8">
<title>Printable sheet preview</title><style>${sheetCss(PAPER, "portrait")}
body{margin:0;background:#e5e5e5}
.page{margin:16px auto;box-shadow:0 1px 6px #0003;background:#fff}
${sheetCss(PAPER, "landscape").split("@media")[0].replace(".sheet", ".landscape .sheet")}
</style></head><body>
<div class="page portrait">${page(false)}</div>
<div class="page landscape">${page(true)}</div>
</body></html>`,
);
await vite.close();
console.log(`wrote ${out}`);
