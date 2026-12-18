import { type Dispatch, type SetStateAction, useState } from "react";

/**
 * **A draft of something that may change underneath it** — a form over a saved record, a
 * text box over a number. Edited freely; put back to `source` whenever the source itself
 * changes, judged by `key` (the source itself when none is given — pass a key for an object
 * made afresh on every render).
 *
 * The usual way to write this is an effect that sets the draft when the source moves, which
 * renders the stale draft first and then again, and which React Compiler refuses. This adjusts
 * during render instead — React's own recommendation for state that follows a prop — so the
 * first frame after a change already shows it.
 */
export function useStateFrom<T>(source: T, key: unknown = source): [T, Dispatch<SetStateAction<T>>] {
  const [state, setState] = useState(source);
  const [seen, setSeen] = useState(key);
  if (!Object.is(seen, key)) {
    setSeen(key);
    setState(source);
  }
  return [state, setState];
}

/**
 * **One identity for as long as the contents are the same.** An object or array a caller
 * builds afresh every render (`{ kind, eventId }`, `rounds.map(…)`), held as the first one
 * until `key` — its contents, said as a string — changes. What a `useMemo` over an object's
 * fields used to be for, in a form React Compiler can keep.
 */
export function usePinned<T>(value: T, key: string): T {
  return useStateFrom(value, key)[0];
}
