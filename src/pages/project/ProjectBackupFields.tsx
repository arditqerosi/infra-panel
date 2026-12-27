import { Button, Select } from "@/components";
import type { ProjectForm } from "@/pages/project/projectForm";
import type { BackupSchedule, Server } from "@/types";

interface ProjectBackupFieldsProps {
  form: ProjectForm;
  /** Where copies can go: every server but the one of the project. */
  otherServers: Server[];
  onChange: (form: ProjectForm) => void;
}

/** When the databases of a project are backed up, and where the copies go. */
export function ProjectBackupFields({ form, otherServers, onChange }: ProjectBackupFieldsProps) {
  return (
    <>
      <div className="flex items-center gap-4">
        <Button
          variant="secondary"
          active={form.backup_before_deploy}
          aria-pressed={form.backup_before_deploy}
          onClick={() => onChange({ ...form, backup_before_deploy: !form.backup_before_deploy })}
        >
          Backup: {form.backup_before_deploy ? "on" : "off"}
        </Button>
        <p className="text-sm text-muted">
          Backs up the project's databases before each deploy. If that fails, nothing is deployed. The last 10 are kept.
        </p>
      </div>

      <div className="grid gap-4 sm:grid-cols-3">
        <Select
          label="Scheduled backup"
          value={form.backup_schedule}
          onChange={(value) => onChange({ ...form, backup_schedule: value as BackupSchedule | "" })}
          options={[
            { value: "", label: "Off" },
            { value: "daily", label: "Every day" },
            { value: "weekly", label: "Every Monday" },
          ]}
        />
        {form.backup_schedule && (
          <Select
            label="At"
            value={String(form.backup_hour)}
            onChange={(value) => onChange({ ...form, backup_hour: Number(value) })}
            options={Array.from({ length: 24 }, (_, hour) => ({ value: String(hour), label: `${String(hour).padStart(2, "0")}:00` }))}
          />
        )}
        <Select
          label="Copy backups to"
          value={form.backup_copy_to}
          onChange={(backup_copy_to) => onChange({ ...form, backup_copy_to })}
          options={[
            { value: "", label: "Nowhere" },
            { value: "local", label: "This computer" },
            ...otherServers.map((server) => ({ value: server.id, label: server.name })),
          ]}
        />
      </div>
      <p className="text-sm text-muted">
        Scheduled backups are made while this app runs. A time that passed while the computer slept is made up for
        when it wakes. The server keeps the last 10 scheduled backups, the copies the last 30. Scheduled backups
        and those made by hand are copied, so a lost server does not take them with it.
      </p>
    </>
  );
}
