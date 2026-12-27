import { Notice } from "@/components/infra/bits";
import type { DockerState } from "@/types";

/** The containers that may stay down once Docker stopped, or all of them when it does not start. */
export function StaysDown({ docker, reboot }: { docker: DockerState; reboot: boolean }) {
  const down = docker.running.filter((container) => !container.comes_back);
  if (reboot && docker.at_boot === "no" && docker.running.length > 0) {
    return (
      <Notice kind="warning">
        Docker does not start with this server, so none of its containers comes back by itself. To change that, run on the server: systemctl enable docker
      </Notice>
    );
  }
  return (
    <>
      {reboot && docker.at_boot === "unknown" && docker.running.length > 0 && (
        <Notice kind="warning">The app could not find out whether Docker starts with this server. If it does not, no container comes back by itself.</Notice>
      )}
      {down.length > 0 && (
        <Notice kind="warning">
          {`These containers may stay down, because of their restart policy. Start them by hand after it:\n${down.map((c) => `${c.name} (${c.policy})`).join("\n")}`}
        </Notice>
      )}
      {docker.starts.length > 0 && (
        <Notice>{`These are stopped now, and Docker starts them again, because their restart policy is always: ${docker.starts.join(", ")}`}</Notice>
      )}
    </>
  );
}
