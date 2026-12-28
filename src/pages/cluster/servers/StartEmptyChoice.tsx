import { Button } from "@/components/Button";
import { Notice } from "@/components/infra/bits";
import type { LostVolume } from "@/types";

interface Props {
  volumes: LostVolume[];
  startEmpty: boolean;
  onStartEmpty: (startEmpty: boolean) => void;
}

/** What the apps do whose data goes with a server. */
export function StartEmptyChoice({ volumes, startEmpty, onStartEmpty }: Props) {
  const managed = volumes.filter(({ managed_by }) => managed_by);
  return (
    <>
      <div className="flex flex-col gap-2">
        <p className="text-sm">What should the apps that use this data do afterwards?</p>
        <div className="flex flex-wrap gap-2">
          <Button variant="secondary" active={!startEmpty} aria-pressed={!startEmpty} onClick={() => onStartEmpty(false)}>
            Stay stopped
          </Button>
          <Button variant="secondary" active={startEmpty} aria-pressed={startEmpty} onClick={() => onStartEmpty(true)}>
            Start again with an empty disk
          </Button>
        </div>
        <p className="text-xs text-muted">
          {startEmpty
            ? "They start on another server without their data. Put a backup back under Data."
            : "They wait until you delete their storage claims yourself."}
        </p>
      </div>
      {startEmpty && managed.length > 0 && (
        <Notice kind="warning">{`These are left alone, because something else looks after them:\n${managed.map(({ claim, managed_by }) => `${claim} (${managed_by})`).join("\n")}`}</Notice>
      )}
    </>
  );
}
