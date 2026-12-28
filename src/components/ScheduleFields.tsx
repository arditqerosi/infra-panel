import { Select } from "@/components/Select";
import type { BackupSchedule, Server } from "@/types";

const HOURS = Array.from({ length: 24 }, (_, hour) => ({ value: String(hour), label: `${String(hour).padStart(2, "0")}:00` }));

export interface ScheduleValue {
  schedule: BackupSchedule | null;
  hour: number;
  /** A server's id, or "local" for this computer. */
  copy_to: string | null;
}

interface Props {
  value: ScheduleValue;
  servers: Server[];
  /** Where backups are not made on this computer, it can hold the copies. */
  thisComputer?: boolean;
  labels?: { schedule: string; copyTo: string };
  onChange: (change: Partial<ScheduleValue>) => void;
}

/** When something is backed up, and where the copies go. Fields for a grid. */
export function ScheduleFields({ value, servers, thisComputer, labels = { schedule: "Scheduled backup", copyTo: "Copy backups to" }, onChange }: Props) {
  return (
    <>
      <Select
        label={labels.schedule}
        value={value.schedule ?? ""}
        onChange={(schedule) => onChange({ schedule: (schedule || null) as BackupSchedule | null })}
        options={[
          { value: "", label: "Off" },
          { value: "daily", label: "Every day" },
          { value: "weekly", label: "Every Monday" },
        ]}
      />
      {value.schedule && <Select label="At" value={String(value.hour)} onChange={(hour) => onChange({ hour: Number(hour) })} options={HOURS} />}
      <Select
        label={labels.copyTo}
        value={value.copy_to ?? ""}
        onChange={(place) => onChange({ copy_to: place || null })}
        options={[{ value: "", label: "Nowhere" }, ...(thisComputer ? [{ value: "local", label: "This computer" }] : []), ...servers.map(({ id, name }) => ({ value: id, label: name }))]}
      />
    </>
  );
}
