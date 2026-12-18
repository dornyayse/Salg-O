// The printable sheet's stylesheet is a template literal, so a backtick inside it ends the
// string and the file stops being TypeScript. It has happened three times, always in a
// comment naming a CSS selector — the natural way to write one, and a build error every
// time.
//
// A build error is not the worst outcome, but it points at a line well below the backtick
// and reads as a syntax error in the JSX. This says what it actually is.
import { readFileSync } from "node:fs";

const file = "src/formats/PrintableSheet.tsx";
const src = readFileSync(new URL(`../${file}`, import.meta.url), "utf8");

let problems = 0;
for (const name of ["SHEET_BASE_CSS", "TOOLBAR_CSS"]) {
  const opener = `const ${name} = \``;
  const at = src.indexOf(opener);
  if (at === -1) continue;
  const from = at + opener.length;
  const body = src.slice(from, src.indexOf("`;", from));
  if (body.includes("`")) {
    console.error(`FAIL ${name} in ${file} contains a backtick, which ends the literal early`);
    console.error("     write selector names in double quotes inside these comments");
    problems += 1;
  }
}
if (problems === 0) console.log("OK   the sheet's stylesheets carry no stray backtick");
process.exit(problems === 0 ? 0 : 1);
