import { Button } from "@/components";
import { ScheduleFields } from "@/components/ScheduleFields";
import type { ProjectForm } from "@/pages/project/projectForm";
import type { Server } from "@/types";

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
        <ScheduleFields
          value={{ schedule: form.backup_schedule || null, hour: form.backup_hour, copy_to: form.backup_copy_to || null }}
          servers={otherServers}
          thisComputer
          onChange={(change) =>
            onChange({
              ...form,
              ...(change.schedule !== undefined && { backup_schedule: change.schedule ?? "" }),
              ...(change.hour !== undefined && { backup_hour: change.hour }),
              ...(change.copy_to !== undefined && { backup_copy_to: change.copy_to ?? "" }),
            })
          }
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
