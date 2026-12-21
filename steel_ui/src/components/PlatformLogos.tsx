import type { SVGProps } from "react";

/**
 * The logos of the places steel runs and of the station it reads, in their own colours: the
 * download tiles, the data-flow diagram and the station. Each takes ordinary SVG props, so it
 * can be nested in a bigger drawing by `x`, `y`, `width` and `height`.
 */
type LogoProps = SVGProps<SVGSVGElement>;

/** Four panes, as Windows 11 draws them. */
export function WindowsLogo(props: LogoProps) {
  return (
    <svg viewBox="0 0 24 24" aria-hidden {...props}>
      <g fill="#0078D4">
        <rect x="2" y="2" width="9.5" height="9.5" />
        <rect x="12.5" y="2" width="9.5" height="9.5" />
        <rect x="2" y="12.5" width="9.5" height="9.5" />
        <rect x="12.5" y="12.5" width="9.5" height="9.5" />
      </g>
    </svg>
  );
}

/**
 * An apple, for the things Apple makes: drawn here as a plain fruit with a leaf, not Apple's
 * own mark, which is theirs to hand out with their badge.
 */
export function AppleLogo(props: LogoProps) {
  return (
    <svg viewBox="0 0 24 24" aria-hidden {...props}>
      <g fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round">
        <path d="M12 7.5c-1.6-1.2-4.2-1.4-5.9.4-2 2.200-1.600 6.300.4 9.300 1.200 1.800 2.800 2.800 4.300 2.100.8-.4 1.600-.4 2.400 0 1.500.7 3.100-.3 4.300-2.100 2-3 2.400-7.100.4-9.300-1.700-1.800-4.300-1.600-5.900-.4z" />
        <path d="M12 7.5c0-2 1-3.500 2.800-4.300" />
      </g>
    </svg>
  );
}

/** A window with a prompt in it, for Linux: its penguin is a drawing, not a logo to redraw. */
export function LinuxLogo(props: LogoProps) {
  return (
    <svg viewBox="0 0 24 24" aria-hidden {...props}>
      <g fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round">
        <rect x="2.5" y="4" width="19" height="16" rx="2.5" />
        <path d="M6.500 9.500l3 2.500-3 2.500M12 15h5" />
      </g>
    </svg>
  );
}

/** The Android head: a half disc, two antennae, two eyes. */
export function AndroidLogo(props: LogoProps) {
  return (
    <svg viewBox="0 0 24 24" aria-hidden {...props}>
      <g fill="#3DDC84" stroke="#3DDC84">
        <path
          stroke="none"
          fillRule="evenodd"
          d="M2 19a10 10 0 0 1 20 0z M6.4 15.2a1.1 1.1 0 1 0 2.2 0a1.1 1.1 0 1 0-2.2 0z M15.4 15.2a1.1 1.1 0 1 0 2.2 0a1.1 1.1 0 1 0-2.2 0z"
        />
        <path fill="none" strokeWidth="1.4" strokeLinecap="round" d="M6.6 11.2 4.6 7.4 M17.4 11.2l2-3.8" />
      </g>
    </svg>
  );
}

/** Any web browser: a globe, in no browser's colours. */
export function BrowserLogo(props: LogoProps) {
  return (
    <svg viewBox="0 0 24 24" aria-hidden {...props}>
      <g fill="none" stroke="#0284C7" strokeWidth="1.6" strokeLinecap="round">
        <circle cx="12" cy="12" r="10" />
        <ellipse cx="12" cy="12" rx="4.2" ry="10" />
        <path d="M2 12h20 M3.6 7h16.8 M3.6 17h16.8" />
      </g>
    </svg>
  );
}

/**
 * SPORTident's signet — the red square with "si" — from the logo package SPORTident hands out,
 * cropped to the square. For the timing station wherever it stands for the device rather than
 * for a cable. Red with white letters on a light page; on a dark one the package's monochrome
 * version, a white square with black letters. The underlay is the letters' colour.
 */
export function SportidentLogo(props: LogoProps) {
  return (
    <svg viewBox="226.77 127.28 354.33 354.33" aria-hidden {...props}>
      <path
        className="fill-white dark:fill-black"
        d="M298.693,127.278h210.473c39.559,0,71.93,32.363,71.93,71.926v210.48c0,39.563-32.371,71.93-71.93,71.93H298.693c-39.559,0-71.922-32.367-71.922-71.93v-210.48C226.771,159.642,259.135,127.278,298.693,127.278z"
      />
      <path fillRule="evenodd" className="fill-[#FF0000] dark:fill-white" d={SIGNET} />
    </svg>
  );
}

/**
 * The same signet in one colour, `currentColor`, with the letters cut out — for a place where
 * it stands beside line icons and takes their colour, as in the event's menu.
 */
export function SportidentMark(props: LogoProps) {
  return (
    <svg viewBox="226.77 127.28 354.33 354.33" fill="currentColor" aria-hidden {...props}>
      <path fillRule="evenodd" d={SIGNET} />
    </svg>
  );
}

/** The red square with the letters "si" cut out of it. */
const SIGNET =
  "M533.932,214.876c0-11.273-3.867-20.691-11.594-28.258s-17.066-11.352-28.016-11.352c-11.27,0-20.77,3.785-28.496,11.352s-11.594,16.984-11.594,28.258c0,11.27,3.867,20.77,11.594,28.496c7.727,7.73,17.227,11.598,28.496,11.598c10.949,0,20.289-3.867,28.016-11.598C530.064,235.646,533.932,226.146,533.932,214.876z M298.693,127.278h210.473c39.559,0,71.930,32.363,71.930,71.926v210.48c0,31.559-20.602,58.535-49.012,68.16V311.29c0-2.348-0.363-3.961-1.098-4.84s-2.422-1.32-5.063-1.32h-83.641c-2.641,0-4.328,0.441-5.063,1.32c-0.73,0.879-1.102,2.492-1.102,4.84v28.621c0,2.344,0.371,3.957,1.102,4.84c0.734,0.879,2.422,1.32,5.063,1.32h33.895v135.543H405.99c2.469-7.133,3.703-14.883,3.703-23.254c0-12.227-2.637-22.371-7.922-30.43c-5.277-8.059-11.949-14.867-20.008-20.43c-7.504-5-15.215-8.82-23.137-11.461c-7.918-2.641-15.145-5.211-21.676-7.715c-6.531-2.5-11.879-5.281-16.051-8.336c-4.168-3.059-6.25-7.363-6.25-12.926c0-7.227,2.57-12.367,7.711-15.422c4.898-2.914,14.906-4.441,22.813-4.578h45.469c2.641,0,4.332-1.191,5.066-2.074c0.73-0.879,1.102-2.492,1.102-4.84v-28.617c0-2.352-0.371-3.965-1.102-4.844c-0.734-0.879-2.422-1.32-5.066-1.32h-49.309c-0.281,0-0.559-0.004-0.840-0.004c-11.395,0-21.609,1.738-30.641,5.211c-9.031,3.477-16.742,8.27-23.137,14.383c-6.391,6.113-11.324,13.34-14.797,21.68c-3.477,8.34-5.215,17.23-5.215,26.68c0,12.23,2.504,22.098,7.504,29.602c5.004,7.504,10.699,13.34,17.094,17.508c6.949,4.727,14.383,8.41,22.301,11.047c7.922,2.641,15.289,5.281,22.094,7.926c6.813,2.641,12.508,5.695,17.094,9.168s6.875,8.27,6.875,14.383c0,7.508-2.5,12.855-7.5,16.051c-1.633,1.039-3.367,1.91-5.207,2.613h-48.266c-39.559,0-71.922-32.367-71.922-71.93v-210.48C226.771,159.642,259.135,127.278,298.693,127.278z";
