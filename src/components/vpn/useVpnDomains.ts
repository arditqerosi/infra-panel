import { useCallback, useEffect, useState } from "react";
import { IBackend, useService } from "@/di";
import { VpnService } from "@/services/vpn.service";
import type { VpnDomain } from "@/types";

/** All private domains. The regular test changes them while the page is open. */
export function useVpnDomains() {
  const backend = useService(IBackend);
  const vpnService = useService(VpnService);
  const [domains, setDomains] = useState<VpnDomain[] | null>(null);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(() => {
    vpnService
      .listDomains()
      .then((found) => {
        setDomains(found);
        setError(null);
      })
      .catch((e) => setError(String(e)));
  }, []);

  useEffect(() => {
    const unlisten = backend.listen<string>("vpn-domains", load);
    unlisten.then(load);
    return () => {
      unlisten.then((stop) => stop());
    };
  }, [load]);

  return { domains, error, load };
}
