/**
 * A runner's id as a slip's link carries it, and how the results board recognises it.
 *
 * Three shapes of id, three answers. A 32-hex id goes in as its first eight characters and is
 * matched by prefix (`lib/qr.ts` says why). A short one goes in whole. Anything else long — a
 * spare place somebody was entered into keeps the draw's `spare-{round}-{class}-{n}`, 73
 * characters — goes in as `~` and an 8-hex FNV-1a of the whole id, because no prefix of it
 * is unique and the whole of it was two lines on a 58mm roll.
 */
export function runnerToken(id: string): string {
  if (/^[0-9a-f]{32}$/.test(id)) return id.slice(0, 8);
  if (id.length <= 16) return id;
  return `~${fnv1a(id)}`;
}

/** Whether `token`, from a link, names the runner `id`. */
export function runnerMatches(id: string, token: string): boolean {
  if (token.startsWith("~")) return token === `~${fnv1a(id)}`;
  // Eight characters at least, so a short mistyped tail cannot light up a stranger. A short
  // id (`c1`) matches only whole.
  return id === token || (token.length >= 8 && id.startsWith(token));
}

function fnv1a(text: string): string {
  let hash = 0x811c9dc5;
  for (let i = 0; i < text.length; i += 1) {
    hash ^= text.charCodeAt(i);
    hash = Math.imul(hash, 0x01000193) >>> 0;
  }
  return hash.toString(16).padStart(8, "0");
}
