import { useCallback } from "react";
import { useSearchParams } from "react-router-dom";

type Views<T extends string> = readonly (readonly [T, string])[];

/** The view that the address names, or the first one when it names none that exists. */
export function viewFrom<T extends string>(views: Views<T>, wanted: string | null): T {
  return views.find(([id]) => id === wanted)?.[0] ?? views[0][0];
}

/**
 * The open view of a page, kept in its address: a link can lead to it, and coming back finds it
 * open. Changing it does not add a step to "back".
 */
export function useUrlView<T extends string>(name: string, views: Views<T>): [T, (view: T) => void] {
  const [params, setParams] = useSearchParams();
  const show = useCallback(
    (view: T) =>
      setParams(
        (before) => {
          const next = new URLSearchParams(before);
          next.set(name, view);
          return next;
        },
        { replace: true },
      ),
    [name, setParams],
  );
  return [viewFrom(views, params.get(name)), show];
}
