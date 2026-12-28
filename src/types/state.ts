import type { ScheduleState } from "@/types/cluster";
import type { Backup, BackupSchedule } from "@/types/project";
import type { SecurityFinding } from "@/types/server";

export interface StateSettings {
  schedule: BackupSchedule | null;
  hour: number;
  /** A server's id */
  copy_to: string | null;
}

export interface StateCopies {
  /** False for a cluster that this app did not create. */
  possible: boolean;
  copies: Backup[];
  copies_error: string | null;
  settings: StateSettings;
  state: ScheduleState | null;
}

export interface RestoreStep {
  title: string;
  server: string;
  commands: string;
}

export interface RestorePlan {
  /** The first control server: the copy goes there. */
  first: string;
  /** Control servers that do not answer. */
  silent: string[];
  steps: RestoreStep[];
}

export interface PreparedServer {
  /** What has to be solved first. Nothing was changed then. */
  findings: SecurityFinding[];
  steps: RestoreStep[];
  silent: string[];
}
