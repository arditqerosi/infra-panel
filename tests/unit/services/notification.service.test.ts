import { describe, expect, it, vi } from "vitest";
import { NotificationService } from "@/services/notification.service";

describe("NotificationService", () => {
  it("keeps the kind of each message, tells listeners, and dismisses one", () => {
    const service = new NotificationService();
    const listener = vi.fn();
    service.shown.subscribe(listener);
    service.success("Saved");
    const warning = service.warning("Careful", "why");
    service.error("Failed");
    expect(service.shown.get().map((one) => one.kind)).toEqual(["success", "warning", "error"]);
    service.dismiss(warning);
    expect(service.shown.get().map((one) => one.title)).toEqual(["Saved", "Failed"]);
    expect(listener).toHaveBeenCalledTimes(4);
  });

  it("shows the same message once", () => {
    const service = new NotificationService();
    service.error("Failed", "offline");
    service.error("Failed", "offline");
    service.error("Failed", "refused");
    expect(service.shown.get()).toHaveLength(2);
  });
});
