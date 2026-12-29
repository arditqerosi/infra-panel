import { useCallback, useEffect, useState } from "react";
import { useService } from "@/di";
import { VpnService } from "@/services/vpn.service";
import type { GatewayState } from "@/types";

const LOOK_EVERY = 30_000;

/** How the gateway is now, looked at again every half minute. Null while it is not known. */
export function useGatewayState(gatewayId: string) {
  const vpnService = useService(VpnService);
  const [state, setState] = useState<GatewayState | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [looking, setLooking] = useState(true);

  const look = useCallback(async () => {
    setLooking(true);
    try {
      setState(await vpnService.gatewayState(gatewayId));
      setError(null);
    } catch (e) {
      // What was seen before is no longer certain.
      setState(null);
      setError(String(e));
    } finally {
      setLooking(false);
    }
  }, [gatewayId]);

  useEffect(() => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    let left = false;
    // The next one only after the answer: a server that hangs must not get a queue of questions.
    const again = () => look().then(() => !left && (timer = setTimeout(again, LOOK_EVERY)));
    again();
    return () => {
      left = true;
      clearTimeout(timer);
    };
  }, [look]);

  return { state, error, looking, look };
}
