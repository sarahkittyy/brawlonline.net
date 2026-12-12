import { useCallback, useLayoutEffect, useRef } from "react";

/**
 * A function that stays the same over renders and always calls the latest `fn`: for a handler passed to a memoized
 * row, which a new function every render would draw again.
 */
export function useStableCallback<A extends unknown[], R>(fn: (...args: A) => R): (...args: A) => R {
  const ref = useRef(fn);
  useLayoutEffect(() => {
    ref.current = fn;
  });
  return useCallback((...args: A) => ref.current(...args), []);
}
