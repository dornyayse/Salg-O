import type { ReactNode } from "react";


/**
 * "Continue with Google", as Google's branding guidelines draw it: the light theme (white,
 * a 1 px `#747775` outline, `#1F1F1F` text) and, in the app's dark theme, the neutral one
 * (`#F2F2F2`, no outline, `#1F1F1F`) — beside Apple's white button there, which a dark Google
 * button made into a mismatched pair; 40 px high, 4 px corners, Roboto Medium 14/20 where the
 * device has it, the four-colour "G" at 20 px whatever the theme. Paired with `AppleButton`,
 * which follows Apple's in the same two themes.
 *
 * The mark is an inline SVG rather than a hosted image so it still renders offline —
 * steel_app embeds this frontend and runs without a network.
 */
export function GoogleButton({
  onClick,
  disabled,
  children,
}: {
  onClick: () => void;
  disabled?: boolean;
  children: ReactNode;
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      disabled={disabled}
      className="inline-flex h-10 w-full cursor-pointer items-center justify-center gap-2.5 rounded-[4px] border border-[#747775] bg-white px-3 font-[Roboto,Arial,sans-serif] text-sm leading-5 font-medium text-[#1F1F1F] transition-colors hover:bg-[#F7F8F8] focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none disabled:cursor-default disabled:opacity-60 dark:border-transparent dark:bg-[#F2F2F2] dark:text-[#1F1F1F] dark:hover:bg-[#E8E8E8]"
    >
      <GoogleMark />
      <span>{children}</span>
    </button>
  );
}

function GoogleMark() {
  return (
    <svg viewBox="0 0 18 18" aria-hidden="true" className="size-5 shrink-0">
      <path
        fill="#4285F4"
        d="M17.64 9.2c0-.64-.06-1.25-.16-1.84H9v3.48h4.84a4.14 4.14 0 0 1-1.8 2.72v2.26h2.92c1.7-1.57 2.68-3.88 2.68-6.62Z"
      />
      <path
        fill="#34A853"
        d="M9 18c2.43 0 4.47-.8 5.96-2.18l-2.92-2.26c-.8.54-1.84.86-3.04.86-2.34 0-4.32-1.58-5.02-3.7H.96v2.34A9 9 0 0 0 9 18Z"
      />
      <path
        fill="#FBBC05"
        d="M3.98 10.72a5.4 5.4 0 0 1 0-3.44V4.94H.96a9 9 0 0 0 0 8.12l3.02-2.34Z"
      />
      <path
        fill="#EA4335"
        d="M9 3.58c1.32 0 2.5.454 3.44 1.346l2.58-2.58C13.46.892 11.43 0 9 0A9 9 0 0 0 .96 4.94l3.02 2.34C4.68 5.16 6.66 3.58 9 3.58Z"
      />
    </svg>
  );
}
