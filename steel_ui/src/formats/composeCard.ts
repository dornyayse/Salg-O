/**
 * **Asking for a card to be put together**, from anywhere in an event — the invented
 * station's controls float over every page, and are not inside any format's screens. The
 * form itself is the format's (`AddReadout` with `demo`), so the asking is passed to whoever
 * is listening there (`ComposeCardHost`), as a card to be assigned is (`requestAssign`).
 */
const listeners = new Set<() => void>();

export function requestComposeCard() {
  for (const listener of listeners) listener();
}

export function onComposeCard(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** Whether anybody would answer: no screen of a format is open on the event's overview. */
export function composeCardHeard(): boolean {
  return listeners.size > 0;
}
