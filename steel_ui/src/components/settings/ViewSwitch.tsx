import { FormattedMessage } from "react-intl";

/** The settings as steps, or all of them as a table. */
export function ViewSwitch({ view, onChange }: { view?: "steps" | "table"; onChange: (view: "steps" | "table") => void }) {
  return (
    <div className="inline-flex rounded-md border p-0.5" role="group">
      {(["steps", "table"] as const).map((v) => (
        <button
          key={v}
          type="button"
          aria-pressed={view === v}
          onClick={() => onChange(v)}
          className="min-h-8 rounded px-3 text-sm font-medium aria-pressed:bg-primary aria-pressed:text-primary-foreground"
        >
          {v === "steps" ? (
            <FormattedMessage defaultMessage="Step by step" description="Shows the settings a step at a time" />
          ) : (
            <FormattedMessage defaultMessage="Table" description="Shows every setting in one table" />
          )}
        </button>
      ))}
    </div>
  );
}
