import { describe, expect, it, vi } from "vitest";
import { Container, IBackend } from "@/di";
import { AppService } from "@/services/app.service";
import { NotificationService } from "@/services/notification.service";

function servicesWith(call: (command: string) => Promise<unknown>) {
  const container = new Container();
  container.register(IBackend, () => ({ call, listen: vi.fn() }) as unknown as IBackend);
  return { app: container.resolve(AppService), notifications: container.resolve(NotificationService) };
}

describe("AppService updates", () => {
  it("keeps the update that a check found", async () => {
    const update = { version: "9.9.9", notes: null };
    const { app } = servicesWith(async () => update);
    await app.checkUpdate();
    expect(app.updates.get().found).toEqual(update);
  });

  it("installs once at a time, notifies of a failure, and clears it on the next try", async () => {
    let fail: (reason: string) => void = () => {};
    const call = vi.fn(() => new Promise<unknown>((_, reject) => (fail = reject)));
    const { app, notifications } = servicesWith(call);

    const first = app.installUpdate();
    app.installUpdate();
    expect(call).toHaveBeenCalledTimes(1);
    expect(app.updates.get().installing).toBe(true);

    fail("offline");
    await first;
    expect(app.updates.get().installing).toBe(false);
    expect(notifications.shown.get()).toMatchObject([{ kind: "error", title: "Update not installed", message: "offline" }]);

    app.installUpdate();
    expect(call).toHaveBeenCalledTimes(2);
    expect(notifications.shown.get()).toEqual([]);
  });
});
