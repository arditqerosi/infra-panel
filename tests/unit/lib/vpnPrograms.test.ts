import { describe, expect, it } from "vitest";
import { canConnect, whyNotConnected } from "@/lib/vpnPrograms";
import type { ConnectionTest, VpnDevice, VpnGateway } from "@/types";

const device = { address: "10.8.0.2" } as VpnDevice;
const gateway = { name: "web-01", subnet: "10.8.0.0/24" } as VpnGateway;
const test: ConnectionTest = { address: "10.8.0.2", reached: true, ms: 21, ping_error: null, seen: true, gateway_error: null, connected: false };
const why = (change: Partial<ConnectionTest>) => whyNotConnected({ ...test, ...change }, device, gateway);

describe("whyNotConnected", () => {
  it("says nothing once connected", () => expect(why({ connected: true })).toBeNull());
  it("names the first thing that is missing", () => {
    expect(why({ address: null, reached: false, seen: false })).toContain("not connected");
    expect(why({ address: "10.8.0.9", reached: false })).toContain("another file");
    expect(why({ reached: false, ping_error: "No ping" })).toContain("No ping");
    expect(why({ reached: false, seen: true })).toContain("does not answer");
    expect(why({ seen: null, gateway_error: "No SSH" })).toContain("No SSH");
    expect(why({ seen: null })).toContain("did not say");
    expect(why({ seen: false })).toContain("does not list");
  });
});

it("never offers the AWS VPN Client", () => {
  expect(canConnect("aws")).toBe(false);
  expect(canConnect("connect") && canConnect("tunnelblick") && canConnect("openvpn")).toBe(true);
});
