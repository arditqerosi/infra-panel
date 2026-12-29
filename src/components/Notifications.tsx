import { useEffect } from "react";
import { useService } from "@/di";
import { NotificationService } from "@/services/notification.service";
import { Button } from "@/components/Button";
import { Notice } from "@/components/infra/bits";
import { useStore } from "@/lib/store";
import type { AppNotification } from "@/types";

const SUCCESS_SHOWN_MS = 6_000;

/** Everything that was pushed to `NotificationService`, over whatever page is open. */
export function Notifications() {
  const notifications = useService(NotificationService);
  const shown = useStore(notifications.shown);
  return (
    <div className="fixed right-4 bottom-4 z-[60] flex max-h-[80vh] w-96 max-w-[calc(100vw-2rem)] flex-col gap-3 overflow-y-auto">
      {shown.map((one) => (
        <Notification key={one.id} notification={one} onDismiss={notifications.dismiss} />
      ))}
    </div>
  );
}

function Notification({ notification, onDismiss }: { notification: AppNotification; onDismiss: (id: number) => void }) {
  const { id, kind, title, message } = notification;

  // Warnings and errors stay until they are dismissed, so that they are not missed.
  useEffect(() => {
    if (kind !== "success") return;
    const timer = setTimeout(() => onDismiss(id), SUCCESS_SHOWN_MS);
    return () => clearTimeout(timer);
  }, [id, kind, onDismiss]);

  return (
    <div role={kind === "error" ? "alert" : "status"} className="shrink-0 rounded-2xl shadow-lift">
      <Notice kind={kind}>
        <div className="flex items-start justify-between gap-3">
          <div className="min-w-0 break-words">
            <p className="font-semibold">{title}</p>
            {message && <p className="mt-1">{message}</p>}
          </div>
          <Button variant="plain" aria-label="Dismiss" onClick={() => onDismiss(id)} className="shrink-0 px-1 hover:opacity-70">
            ✕
          </Button>
        </div>
      </Notice>
    </div>
  );
}
