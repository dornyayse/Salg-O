import { docToHtml } from "./docToHtml";
import { renderTemplate, type SlipData } from "./render";
import type { Slip } from "./template";
import { BROWSER_PRINTER, printSlipThermally, rememberedPrinter } from "./thermal";
import type { SlipLabels } from "./escpos";

/**
 * Putting a rendered slip on paper.
 *
 * Into a hidden `<iframe srcdoc>` rather than a new window, for two reasons that both
 * matter at a finish: a popup is blocked by default and the person who needs the paper is
 * not the person who will work out why nothing happened; and a new window steals the focus
 * from a screen somebody is watching cards land on.
 *
 * # The sandbox
 *
 * `sandbox="allow-same-origin allow-modals"` — deliberately **without `allow-scripts`**.
 *
 * The template is HTML written by a global administrator, so it is trusted in the ordinary
 * sense; that is exactly why it should not also be the thing keeping the page safe. Without
 * `allow-scripts` nothing in a template can execute however it is written or however it got
 * there, and a mistake in the editor stays a mistake about paper. `allow-same-origin` is
 * what lets this call `print()` on the frame at all, and `allow-modals` is what lets the
 * print dialog open inside it.
 */

/** How long to leave the frame in the document after asking for the dialog. */
const LINGER_MS = 60_000;

export async function printSlip(slip: Slip, data: SlipData, labels?: SlipLabels) {
  // A paired thermal printer wins, and not as an optimisation: on the Android app the frame
  // below is a no-op — the WebView does not implement `window.print()`, it just returns — so
  // this is the only path that produces paper there. The browser's dialog only when it was
  // chosen: with no choice, nothing prints (`BROWSER_PRINTER`).
  //
  // A printer that is set up and then fails is allowed to throw. That is deliberate: the bug
  // this whole path exists to fix was printing that failed without saying so.
  if (await printSlipThermally(data, labels, slip)) return;
  if (rememberedPrinter() !== BROWSER_PRINTER) return;

  if (typeof document === "undefined") return;

  const frame = document.createElement("iframe");
  frame.setAttribute("aria-hidden", "true");
  frame.setAttribute("sandbox", "allow-same-origin allow-modals");
  // Off-screen rather than `display: none`: a frame that is not laid out has nothing to
  // print, and some browsers give it a zero-height page.
  frame.style.cssText =
    "position:fixed;right:0;bottom:0;width:80mm;height:200mm;border:0;opacity:0;pointer-events:none;";
  frame.srcdoc =
    slip.kind === "doc" ? docToHtml(slip.doc, data) : renderTemplate(slip.html, data);

  const away = () => {
    if (frame.parentNode) frame.parentNode.removeChild(frame);
  };

  frame.addEventListener("load", () => {
    const view = frame.contentWindow;
    if (!view) {
      away();
      return;
    }
    try {
      view.focus();
      view.print();
    } catch {
      // A browser that refuses to print a frame. Nothing to recover: the operator still
      // has the read on screen, and the row's action can be pressed again.
    }
    // Not removed on the `afterprint` event: it does not fire in every browser, and a
    // frame torn down while the dialog is still open cancels the job in some of them. A
    // minute is longer than anybody spends in a print dialog and short enough that a
    // desk printing all afternoon does not accumulate them.
    window.setTimeout(away, LINGER_MS);
  });

  document.body.appendChild(frame);
}
