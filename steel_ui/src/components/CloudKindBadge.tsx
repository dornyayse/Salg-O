import { FormattedMessage } from "react-intl";

import type { CloudKind } from "@/api/cloudChoice";
import { Badge } from "@/components/ui/badge";
import { cn } from "@/lib/utils";

/**
 * Whether the deployment being named holds real races or is somewhere to practise.
 *
 * # Why a badge and not a label
 *
 * The deployments are called "Production" and "Development", which tells whoever chose
 * those names exactly what they mean and tells nobody else anything. Somebody handed a
 * laptop at a venue reads "Development" as a version number — and the two machines look
 * identical, run the same build, and have the same screens. The mistake this exists to
 * prevent is somebody entering a morning's real entries into the test deployment, or worse,
 * practising on Saturday's actual race.
 *
 * # Only the test one is drawn
 *
 * **Test** is loud: it is the answer that should stop somebody. **Real** is the default that
 * almost nobody changes, so it is not drawn at all — a badge shown constantly in the ordinary
 * case stops being read within a day, and then it is not there when it matters.
 *
 * `kind` is optional throughout because an older machine's `/api/version` does not carry
 * it, and because a deployment reached through `STEEL_CLOUD_URL` that is not on this
 * machine's list has no kind to report. Both render nothing rather than guessing — a badge
 * that says "Real" because nothing said otherwise is the exact failure this is here to
 * prevent.
 */
export function CloudKindBadge({
  kind,
  className,
}: {
  kind: CloudKind | null | undefined;
  className?: string;
}) {
  if (kind !== "test") return null;
  return (
    <Badge
      variant="outline"
      className={cn("border-amber-500/60 bg-amber-500/15 text-amber-700 dark:text-amber-300", className)}
    >
      <FormattedMessage
        defaultMessage="Test"
        description="Badge marking a deployment that holds practice data rather than real races"
      />
    </Badge>
  );
}
