import type { ChosenServer } from "@/types";

/** An even number survives no more than one less, so 2 and 4 are not offered. */
export const CONTROL_COUNTS = [1, 3, 5];

export const recommendedControls = (servers: number) => (servers >= 3 ? 3 : 1);

/** The first `controls` of the chosen servers run Kubernetes itself. */
export function withRoles(serverIds: string[], controls: number): ChosenServer[] {
  return serverIds.map((server_id, index) => ({ server_id, role: index < controls ? "control" : "worker" }));
}

/** What a dead control server means for the cluster. */
export function survives(controls: number): string {
  if (controls === 1) {
    return "If the control server dies, the whole cluster can no longer be managed, and apps are not moved to other servers.";
  }
  const dead = (controls - 1) / 2;
  return `The cluster goes on when ${dead} of the ${controls} control servers ${dead === 1 ? "dies" : "die"}.`;
}

/** How many of `added` new servers can become control servers next to `now` of them. 0 is always possible. */
export function controlsToAdd(now: number, added: number): number[] {
  return [0, ...CONTROL_COUNTS.map((count) => count - now).filter((more) => more > 0 && more <= added)];
}

/** Up to 3 control servers: more only make the cluster slower to agree. */
export const recommendedToAdd = (now: number, added: number) => (now < 3 && 3 - now <= added ? 3 - now : 0);
