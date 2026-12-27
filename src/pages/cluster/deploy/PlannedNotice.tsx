import { Button } from "@/components";
import { Notice } from "@/components/infra/bits";
import { formatTime } from "@/lib/format";
import type { PlannedRun, Version } from "@/types";

interface PlannedNoticeProps {
  planned: PlannedRun;
  versions: Version[] | null;
  onCancel: () => void;
}

/** The run that is planned for later. */
export function PlannedNotice({ planned, versions, onCancel }: PlannedNoticeProps) {
  return (
    <Notice>
      <div className="flex items-center gap-3">
        <span>
          {planned.kind === "rollback" ? "Rollback to" : "Deploy of"}{" "}
          <b>{versions?.find((v) => v.id === planned.version)?.label ?? planned.version.slice(0, 12)}</b> planned for {formatTime(planned.at)}.
        </span>
        <Button size="sm" variant="danger" className="ml-auto" onClick={onCancel}>
          Cancel the plan
        </Button>
      </div>
    </Notice>
  );
}
