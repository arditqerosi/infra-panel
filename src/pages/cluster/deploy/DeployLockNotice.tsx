import { Button } from "@/components";
import { Notice } from "@/components/infra/bits";
import { formatTime } from "@/lib/format";
import type { LockInfo } from "@/types";

interface DeployLockNoticeProps {
  lock: LockInfo;
  /** Someone may release it by force from here. */
  canRelease: boolean;
  onRelease: () => void;
}

/** Who holds the deploy lock. */
export function DeployLockNotice({ lock, canRelease, onRelease }: DeployLockNoticeProps) {
  return (
    <Notice kind={lock.expired ? "warning" : "info"}>
      <div className="flex items-center gap-3">
        <span>
          Deploy lock held by <b>{lock.holder}</b> since {formatTime(lock.since)}
          {lock.expired ? " — it has expired (its holder stopped renewing it)." : "."}
        </span>
        {canRelease && (
          <Button size="sm" variant="danger" className="ml-auto" onClick={onRelease}>
            Release by force
          </Button>
        )}
      </div>
    </Notice>
  );
}
