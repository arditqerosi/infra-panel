import { useCallback, useEffect, useState } from "react";
import { IBackend, useService } from "@/di";

/**
 * Work that goes on on a server while nobody looks: what is known of it now, and each change that
 * arrives as `event`. `load` must be stable.
 */
export function useServerRun<T extends { server_id: string }>(
  event: string,
  serverId: string,
  load: (serverId: string) => Promise<T | null>,
): [T | null, () => void] {
  const backend = useService(IBackend);
  const [run, setRun] = useState<T | null>(null);

  const reload = useCallback(() => {
    // Without a connection there is nothing to show, and the page says so itself.
    load(serverId).then(setRun).catch(() => {});
  }, [load, serverId]);

  useEffect(() => {
    const unlisten = backend.listen<T>(event, ({ payload }) => {
      if (payload.server_id === serverId) setRun(payload);
    });
    // Only once somebody listens, or a change in between is lost.
    unlisten.then(reload);
    return () => {
      unlisten.then((stop) => stop());
    };
  }, [event, serverId, reload]);

  return [run, reload];
}
