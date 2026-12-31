import { useEffect, useState } from "react";
import { NOT_GUARDED, type Guarded } from "@/lib/gitops";
import type { Guard } from "@/types";

/** `load`: null when no tool can manage the object. */
export function useGuard(load: (() => Promise<Guard>) | null, deps: unknown[]): Guarded {
  const [guarded, setGuarded] = useState<Guarded>({ ...NOT_GUARDED, asked: load !== null });
  useEffect(() => {
    let cancelled = false;
    const show = (next: Partial<Guarded>) => !cancelled && setGuarded({ ...NOT_GUARDED, asked: load !== null, ...next });
    show({});
    load?.().then(
      (guard) => show({ guard }),
      (e) => show({ error: String(e) }),
    );
    return () => {
      cancelled = true;
    };
  }, deps);
  return guarded;
}
