/**
 * Whether an entry runs a round — the browser's copy of `multiday::enters`, for the screens
 * that compare an entry with a round's start list before the server is asked anything.
 *
 * `stage_ids` lists the rounds; empty is every round. A draw's spare place with none of its
 * own (`spare-{round}-…`) belongs to the round its id names.
 */
export function enters(entry: { id?: string; stage_ids?: unknown }, stageId: string): boolean {
  const ids = Array.isArray(entry.stage_ids) ? entry.stage_ids.map(String).filter(Boolean) : [];
  if (ids.length > 0) return ids.includes(stageId);
  const id = String(entry.id ?? "");
  return !id.startsWith("spare-") || id.startsWith(`spare-${stageId}-`);
}
