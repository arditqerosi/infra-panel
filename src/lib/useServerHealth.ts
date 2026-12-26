import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api } from "@/api";
import type { ServerHealth } from "@/types";

/** What the background check last saw, by server id. Follows every new check. */
export function useServerHealth(): Record<string, ServerHealth> {
  const [health, setHealth] = useState<Record<string, ServerHealth>>({});

  useEffect(() => {
    api.serverHealth().then(setHealth).catch(() => {});
    const unlisten = listen<Record<string, ServerHealth>>("server-health", (event) => setHealth(event.payload));
    return () => {
      unlisten.then((stop) => stop());
    };
  }, []);

  return health;
}
