// Start's own client entry, with one wait in front of it: the default language's catalogue
// (`i18n.ts`) is its own chunk now, and hydrating before it arrived rendered the shell's
// Hungarian as untranslated ids — a hydration mismatch on every page. The root route's loader
// awaits it for the prerender; on the client that loader's answer comes from the shell, so the
// wait has to be here.
import { StrictMode, startTransition } from "react";
import { hydrateRoot } from "react-dom/client";
import { StartClient } from "@tanstack/react-start/client";

import { DEFAULT_LOCALE, loadCatalog, preferredLocale } from "@/i18n";

void loadCatalog(preferredLocale());
void loadCatalog(DEFAULT_LOCALE)
  .catch(() => undefined)
  .then(() => {
    startTransition(() => {
      hydrateRoot(
        document,
        <StrictMode>
          <StartClient />
        </StrictMode>,
      );
    });
  });
