import { useEffect, useState } from "react";
import { Spinner } from "@/components";
import { Notice } from "@/components/infra/bits";

export function useLoad<T>(load: () => Promise<T>, deps: unknown[]) {
  const [data, setData] = useState<T | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    let cancelled = false;
    setData(null);
    setError(null);
    load()
      .then((result) => !cancelled && setData(result))
      .catch((e) => !cancelled && setError(String(e)));
    return () => {
      cancelled = true;
    };
  }, deps);
  return { data, error };
}

export function Loading({ error }: { error: string | null }) {
  return error ? <Notice kind="error">{error}</Notice> : <Spinner />;
}
