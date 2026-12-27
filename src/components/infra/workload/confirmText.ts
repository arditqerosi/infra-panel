import type { Instance, Workload } from "@/types";

/** An action that waits for a yes. */
export type Pending =
  | { kind: "restart" }
  | { kind: "rerun" }
  | { kind: "suspend" }
  | { kind: "delete-pod"; instance: Instance }
  | { kind: "resume" };

interface ConfirmText {
  title: string;
  message: string;
  danger: boolean;
}

/** What is asked before `pending` is done to `workload`. */
export function confirmText(pending: Pending, workload: Workload): ConfirmText {
  const suspended = workload.status === "suspended";
  const texts: Record<Pending["kind"], ConfirmText> = {
    restart: {
      title: `Restart ${workload.name}?`,
      message:
        workload.kind === "Deployment" || workload.kind === "StatefulSet" || workload.kind === "DaemonSet"
          ? "Its pods are replaced one after another (a rolling restart)."
          : "The container is stopped and started again.",
      danger: false,
    },
    rerun: {
      title: `Run ${workload.name} now?`,
      message:
        workload.kind === "CronJob"
          ? "A Job is created from the schedule's template and runs once, now."
          : "The finished Job is deleted and created again with the same spec.",
      danger: false,
    },
    suspend: {
      title: suspended ? `Resume ${workload.name}?` : `Pause ${workload.name}?`,
      message: suspended
        ? "It runs again at the next time of its schedule."
        : "It starts nothing until it is resumed. A Job that runs now goes on. The next deploy can resume it.",
      danger: false,
    },
    resume: {
      title: "Resume autoscaling?",
      message: `${workload.autoscaler?.kind ?? "The autoscaler"} sets the number of replicas again.`,
      danger: false,
    },
    "delete-pod": {
      title: "Delete this pod?",
      message: `${pending.kind === "delete-pod" ? pending.instance.name : ""} is stopped. Its controller starts a new one.`,
      danger: true,
    },
  };
  return texts[pending.kind];
}
