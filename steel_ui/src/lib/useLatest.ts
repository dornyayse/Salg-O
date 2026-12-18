import { type RefObject, useLayoutEffect, useRef } from "react";

/**
 * **The latest value, for code that runs later** — a timer, a socket handler, a callback made
 * once. Writing `ref.current = value` in the component body is what this replaces: a render may
 * be thrown away or run twice, so a ref written there can hold a value that never reached the
 * screen, and React Compiler refuses it. Updated after each commit instead, before any effect.
 * Not for rendering: read it in effects and handlers only.
 */
export function useLatest<T>(value: T): RefObject<T> {
  const ref = useRef(value);
  useLayoutEffect(() => {
    ref.current = value;
  });
  return ref;
}
