import { APP_NAME, APP_NAME_O } from "@/lib/brand";

/**
 * The application's name as a wordmark: its last letter `APP_NAME_O.scale` times the size of
 * the rest, moved down until its centre sits `lift` above the hyphen's. Its own font size, so
 * it takes its own width rather than crowding the hyphen; no line height of its own, so the
 * line keeps its height; the text is still the plain name for copying and a screen reader.
 *
 * Moved by a transform and not by relative positioning or `vertical-align`, whose offset the
 * browser rounds to whole pixels: at 18 px a 1.8 px drop came out as 2 in the header and as
 * almost nothing in a sentence. A transform lands within half a pixel everywhere.
 */
const { scale, lift, letterCentre, hyphenCentre } = APP_NAME_O;
/** In the letter's own em, which is what `translateY` in it is measured in. */
const DROP_EM = (scale * letterCentre - hyphenCentre - lift) / scale;

export function AppName({ className }: { className?: string }) {
  const lead = APP_NAME.slice(0, -1);
  const last = APP_NAME.slice(-1);
  return (
    <span className={className ? `whitespace-nowrap ${className}` : "whitespace-nowrap"}>
      {lead}
      <span className="inline-block" style={{ fontSize: `${scale}em`, lineHeight: 0, transform: `translateY(${DROP_EM.toFixed(3)}em)` }}>
        {last}
      </span>
    </span>
  );
}
