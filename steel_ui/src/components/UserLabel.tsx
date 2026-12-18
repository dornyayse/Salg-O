/**
 * Shows a person by name where steel knows one, and by uid where it does not.
 *
 * The uid stays visible as a title attribute either way — it is the identifier admins
 * actually paste around, so hiding it entirely would make the member lists harder to
 * work with, not easier.
 *
 * A helper who signed in with the race's phrase has no profile to look a name up in, so
 * their uid is all there is — but it ends in the handle they were given (`anna#546`),
 * which is a readable thing rather than an opaque one, so that part is what is shown.
 */
export function UserLabel({
  uid,
  name,
  isYou,
  youLabel,
}: {
  uid: string;
  name: string | null;
  isYou?: boolean;
  youLabel?: React.ReactNode;
}) {
  return (
    <span className="min-w-0 flex-1 truncate" title={uid}>
      {name ? (
        <span className="text-sm">{name}</span>
      ) : (
        <span className="font-mono text-xs">{venueHandleOf(uid) ?? uid}</span>
      )}
      {isYou ? <span className="ml-1 text-sm text-muted-foreground">{youLabel}</span> : null}
    </span>
  );
}

/** The `anna#546` at the end of a venue uid, or nothing if this is not one. */
function venueHandleOf(uid: string): string | null {
  if (!uid.startsWith("venue:")) return null;
  const handle = uid.slice(uid.lastIndexOf(":") + 1);
  return handle || null;
}
