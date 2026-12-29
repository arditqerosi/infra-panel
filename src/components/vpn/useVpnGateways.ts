import { useCallback, useEffect, useState } from "react";
import { useService } from "@/di";
import { VpnService } from "@/services/vpn.service";
import type { VpnGateway } from "@/types";

/** All gateways, and how to read them again. */
export function useVpnGateways() {
  const vpnService = useService(VpnService);
  const [gateways, setGateways] = useState<VpnGateway[] | null>(null);
  const [error, setError] = useState<string | null>(null);

  const reload = useCallback(() => {
    vpnService
      .listGateways()
      .then((found) => {
        setGateways(found);
        setError(null);
      })
      .catch((e) => setError(String(e)));
  }, []);

  useEffect(reload, [reload]);

  return { gateways, error, reload };
}
