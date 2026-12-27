import { useEffect, useState } from "react";
import { useService } from "@/di";
import { AppService } from "@/services/app.service";
import { Button } from "@/components/Button";
import { Card } from "@/components/Card";
import { Select } from "@/components/Select";
import { Notice } from "@/components/infra/bits";
import type { LockState } from "@/types";

const TIMES = [
  { value: "", label: "Off" },
  { value: "1", label: "After 1 minute" },
  { value: "5", label: "After 5 minutes" },
  { value: "15", label: "After 15 minutes" },
  { value: "60", label: "After 1 hour" },
];

export function AppLockSettings() {
  const appService = useService(AppService);
  const [state, setState] = useState<LockState | null>(null);
  const [error, setError] = useState<string | null>(null);

  const load = () => appService.lockState().then(setState).catch((e) => setError(String(e)));
  useEffect(() => {
    load();
  }, []);

  // Only a Mac can ask who it is.
  if (!state?.available) return null;

  return (
    <Card className="p-6">
      <h3 className="text-lg font-semibold text-ink">Lock with Touch ID</h3>
      <p className="mt-1 mb-4 text-sm text-muted">
        Asks for Touch ID or the password of this Mac when the app starts, and after a time without a click or a key.
        Checks, notifications, backups and auto-deploy go on while it is locked. It keeps others away from the open app;
        it does not protect against somebody who has your Mac password.
      </p>
      {error && (
        <div className="mb-3">
          <Notice kind="error">{error}</Notice>
        </div>
      )}
      <div className="flex flex-wrap items-end gap-3">
        <Select
          className="w-52"
          value={state.minutes?.toString() ?? ""}
          options={TIMES}
          onChange={(value) => {
            setError(null);
            appService.setAppLock(value ? Number(value) : null).then(load).catch((e) => setError(String(e)));
          }}
        />
        {state.minutes != null && (
          <Button variant="secondary" onClick={() => appService.lockApp().catch((e) => setError(String(e)))}>
            Lock now
          </Button>
        )}
      </div>
    </Card>
  );
}
