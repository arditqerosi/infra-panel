import { useEffect, useState } from "react";
import { useService } from "@/di";
import { PackagesService } from "@/services/packages.service";
import type { ChartSource } from "@/types";

/** The sources of this app. Reading them asks those again that were not asked for a day. */
export function useSources() {
  const packagesService = useService(PackagesService);
  const [sources, setSources] = useState<ChartSource[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    packagesService
      .listSources(false)
      .then(setSources)
      .catch((e) => setError(String(e)));
  }, []);
  return { sources, setSources, error };
}
