import type { ReactNode } from "react";

/**
 * "Continue with Apple", as Apple's guidelines draw it: the **white, outlined** style on the
 * app's light theme — a black outline, black mark and text, so it pairs with Google's light
 * button above it — and the **white** style on the dark theme, as Apple asks for a dark
 * background. The system font, the mark in one colour and never recoloured, the same 40 px
 * height and corners as the Google button (`GoogleButton`). Inline so it renders offline.
 */
export function AppleButton({ onClick, disabled, children }: { onClick: () => void; disabled?: boolean; children: ReactNode }) {
  return (
    <button
      type="button"
      onClick={onClick}
      disabled={disabled}
      className="inline-flex h-10 w-full cursor-pointer items-center justify-center gap-2 rounded-[4px] border border-black bg-white px-3 font-[-apple-system,BlinkMacSystemFont,'Helvetica_Neue',Arial,sans-serif] text-[15px] leading-5 font-medium text-black transition-colors hover:bg-neutral-50 focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none disabled:cursor-default disabled:opacity-60 dark:border-white dark:bg-white dark:hover:bg-neutral-100"
    >
      <svg viewBox="0 0 24 24" aria-hidden="true" className="size-[17px] shrink-0 fill-current">
        <path d="M12.152 6.896c-.948 0-2.415-1.078-3.96-1.04-2.04.027-3.91 1.183-4.961 3.014-2.117 3.675-.546 9.103 1.519 12.09 1.013 1.454 2.208 3.09 3.792 3.039 1.52-.065 2.09-.987 3.935-.987 1.831 0 2.35.987 3.96.948 1.637-.026 2.676-1.48 3.676-2.948 1.156-1.688 1.636-3.325 1.662-3.415-.039-.013-3.182-1.221-3.22-4.857-.026-3.04 2.48-4.494 2.597-4.559-1.429-2.09-3.623-2.324-4.39-2.376-2-.156-3.675 1.09-4.61 1.09zM15.53 3.83c.843-1.012 1.4-2.427 1.245-3.83-1.207.052-2.662.805-3.532 1.818-.78.896-1.454 2.338-1.273 3.714 1.338.104 2.715-.688 3.559-1.701" />
      </svg>
      <span>{children}</span>
    </button>
  );
}
