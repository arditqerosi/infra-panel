import { useCallback, useEffect, useRef, useState } from "react";
import { useService } from "@/di";
import { VpnService } from "@/services/vpn.service";
import type { ConnectionTest } from "@/types";

const LOOK_EVERY = 4_000;

/** Waits until this computer is connected. `test` asks at once, and the gateway too. */
export function useConnectionTest(deviceId: string) {
  const vpnService = useService(VpnService);
  const [result, setResult] = useState<ConnectionTest | null>(null);
  /** While waiting, "not connected yet" is no error. It is one when the person asked. */
  const [asked, setAsked] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [testing, setTesting] = useState(false);
  const done = useRef(false);

  const take = (found: ConnectionTest) => {
    done.current ||= found.connected;
    setResult(found);
  };

  useEffect(() => {
    let left = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    done.current = false;
    const again = async () => {
      try {
        const found = await vpnService.testConnection(deviceId, true);
        if (left || done.current) return;
        take(found);
        setError(null);
      } catch (e) {
        if (left || done.current) return;
        setError(String(e));
      }
      if (!done.current) timer = setTimeout(again, LOOK_EVERY);
    };
    again();
    return () => {
      left = true;
      clearTimeout(timer);
    };
  }, [deviceId]);

  const test = useCallback(async () => {
    setTesting(true);
    try {
      const found = await vpnService.testConnection(deviceId, false);
      // It may have connected while this older question was still open.
      if (done.current && !found.connected) return;
      take(found);
      setAsked(true);
      setError(null);
    } catch (e) {
      setError(String(e));
    } finally {
      setTesting(false);
    }
  }, [deviceId]);

  return { result, asked, error, testing, test };
}
