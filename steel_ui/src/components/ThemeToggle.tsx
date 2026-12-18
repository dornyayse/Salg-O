import { MoonIcon, SunIcon } from "lucide-react";
import { useEffect, useSyncExternalStore } from "react";
import { useIntl } from "react-intl";

import { Button } from "@/components/ui/button";
import { applyTheme, currentTheme, THEME_STORAGE_KEY } from "@/theme/theme";

/**
 * Light/dark switch for the header.
 *
 * Which icon is visible is decided by CSS (`dark:` variants), not by React state, so
 * the server and client render byte-identical markup and hydration cannot mismatch —
 * the class on `<html>` is the single source of truth and it is already correct before
 * React runs.
 */
export function ThemeToggle({ className }: { className?: string } = {}) {
  const intl = useIntl();
  // Only used to re-render the accessible label; the visuals are pure CSS. Read off the
  // `dark` class on the document, which is where the theme lives; "light" on the server.
  const theme = useSyncExternalStore(subscribeTheme, currentTheme, () => "light" as const);

  useEffect(() => {
    // Follow the OS while the user has not made an explicit choice.
    const media = window.matchMedia("(prefers-color-scheme: dark)");
    const onChange = (event: MediaQueryListEvent) => {
      if (localStorage.getItem(THEME_STORAGE_KEY)) {
        return;
      }
      document.documentElement.classList.toggle("dark", event.matches);
    };
    media.addEventListener("change", onChange);
    return () => media.removeEventListener("change", onChange);
  }, []);

  const toggle = () => applyTheme(currentTheme() === "dark" ? "light" : "dark");

  return (
    <Button
      variant="ghost"
      size="icon"
      className={className}
      onClick={toggle}
      title={intl.formatMessage({
        defaultMessage: "Switch between light and dark mode",
        description: "Tooltip on the theme toggle",
      })}
      aria-label={
        theme === "dark"
          ? intl.formatMessage({
              defaultMessage: "Switch to light mode",
              description: "Theme toggle label when dark is active",
            })
          : intl.formatMessage({
              defaultMessage: "Switch to dark mode",
              description: "Theme toggle label when light is active",
            })
      }
    >
      <SunIcon className="size-4 dark:hidden" />
      <MoonIcon className="hidden size-4 dark:block" />
    </Button>
  );
}

/** Calls back whenever the document's `dark` class changes, whoever changed it. */
function subscribeTheme(onChange: () => void): () => void {
  const observer = new MutationObserver(onChange);
  observer.observe(document.documentElement, { attributes: true, attributeFilter: ["class"] });
  return () => observer.disconnect();
}
