import { Languages } from "lucide-react";
import { useIntl } from "react-intl";

import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { LOCALES, type Locale } from "@/i18n";

/**
 * Picking the interface language.
 *
 * The choice lives in the root route rather than here, because `IntlProvider` is what
 * has to re-render for it to take effect — this control only reports it upwards.
 */
export function LocaleToggle({ onChange }: { onChange: (next: Locale) => void }) {
  const intl = useIntl();

  return (
    <Select value={intl.locale} onValueChange={(next) => onChange(next as Locale)}>
      <SelectTrigger
        size="sm"
        className="w-auto gap-1.5 border-none bg-transparent shadow-none hover:bg-accent"
        aria-label={intl.formatMessage({
          defaultMessage: "Language",
          description: "Accessible label of the language picker",
        })}
      >
        <Languages className="size-4" aria-hidden />
        <SelectValue />
      </SelectTrigger>
      <SelectContent align="end">
        {LOCALES.map((locale) => (
          <SelectItem key={locale.code} value={locale.code}>
            {locale.label}
          </SelectItem>
        ))}
      </SelectContent>
    </Select>
  );
}
