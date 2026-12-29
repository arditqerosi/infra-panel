import { expect, it } from "vitest";
import type { VpnGateway } from "@/types";
import { isMainDomain, vpnTarget } from "@/lib/vpnDomains";

it("asks before a main domain is closed", () => {
  for (const main of ["example.com", "www.example.com", "example.co.uk", "www.example.com.al"]) expect(isMainDomain(main), main).toBe(true);
  for (const other of ["staging.example.com", "a.b.example.com", "staging.example.co.uk"]) expect(isMainDomain(other), other).toBe(false);
});

it("leads the name to the gateway, or into the cluster", () => {
  const gateway = { subnet: "10.8.0.0/24" } as VpnGateway;
  expect(vpnTarget(gateway, null)).toBe("10.8.0.1");
  expect(vpnTarget(gateway, { target: "10.0.0.5", allow: "10.0.0.9/32" })).toBe("10.0.0.5");
});
