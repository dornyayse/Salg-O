import { useState } from "react";

import { useAvatarUrl } from "@/api/person";
import { cn } from "@/lib/utils";

/**
 * Somebody's picture by uid: their own or their Gravatar through the deployment
 * (`steel_event::avatars`), else the address their sign-in provider gave — which goes stale —
 * else their initial. The referrer is withheld from the provider.
 */
export function PersonPicture({
  uid,
  picture,
  name,
  className,
}: {
  uid: string;
  picture?: string | null;
  name: string;
  className?: string;
}) {
  const ours = useAvatarUrl(uid);
  const [failed, setFailed] = useState<string[]>([]);
  const src = [ours, picture].find((url): url is string => Boolean(url) && !failed.includes(url!));
  const shared = cn("size-7 shrink-0 rounded-full", className);
  if (src) {
    return (
      <img
        src={src}
        alt=""
        // A long list asks the deployment (and it Gravatar) only for the rows scrolled to.
        loading="lazy"
        referrerPolicy="no-referrer"
        className={cn(shared, "object-cover")}
        onError={() => setFailed((was) => [...was, src])}
      />
    );
  }
  return (
    <span aria-hidden className={cn(shared, "grid place-items-center bg-muted text-xs font-medium text-muted-foreground")}>
      {[...name][0]?.toUpperCase() ?? "·"}
    </span>
  );
}
