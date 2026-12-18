import type { Backend } from "@/api/client";
import { type EventSchemaBinding, useEventSchemas } from "@/api/events";
import { useFormatTranslators } from "@/formats/catalog";

/**
 * The format an event runs, named rather than shown as ids.
 *
 * Falls back to the stored ids when the plugin that provided the schema has since been
 * removed — an event still runs the format it was created as, and saying so is more
 * use than saying nothing.
 */
export function SchemaLabel({
  schema,
  backend = "online",
}: {
  schema: EventSchemaBinding;
  /**
   * Which server to ask what this format is called.
   *
   * The desktop app's own list is read from its own database, and the formats it can name
   * are the ones installed *there* — an event held on a machine with no signal must still
   * say what it runs.
   */
  backend?: Backend;
}) {
  const schemas = useEventSchemas(backend);
  // The name was written by the plugin, so it is translated against the plugin's own
  // catalogue — the app has never seen this string and has no message for it.
  const t = useFormatTranslators();
  const known = schemas.data.find(
    (option) => option.plugin_id === schema.plugin_id && option.id === schema.schema_id,
  );
  return (
    <span className="truncate">
      {known ? t(schema.plugin_id, known.name) : `${schema.plugin_id}: ${schema.schema_id}`}
    </span>
  );
}
