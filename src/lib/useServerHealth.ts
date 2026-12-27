import { useEffect, useState } from "react";
import { IBackend, useService } from "@/di";
import { ServerService } from "@/services/server.service";
import type { ServerHealth } from "@/types";

/** What the background check last saw, by server id. Follows every new check. */
export function useServerHealth(): Record<string, ServerHealth> {
  const backend = useService(IBackend);
  const serverService = useService(ServerService);
  const [health, setHealth] = useState<Record<string, ServerHealth>>({});

  useEffect(() => {
    serverService.serverHealth().then(setHealth).catch(() => {});
    const unlisten = backend.listen<Record<string, ServerHealth>>("server-health", (event) => setHealth(event.payload));
    return () => {
      unlisten.then((stop) => stop());
    };
  }, []);

  return health;
}
