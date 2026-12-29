import { Injectable } from "@/di";
import { Store } from "@/lib/store";
import type { AppNotification, NotificationKind } from "@/types";

/** Messages that are shown over every page, also when the page that caused them is gone. */
@Injectable()
export class NotificationService {
  readonly shown = new Store<AppNotification[]>([]);
  private lastId = 0;

  readonly success = (title: string, message?: string) => this.push("success", title, message);
  readonly warning = (title: string, message?: string) => this.push("warning", title, message);
  readonly error = (title: string, message?: string) => this.push("error", title, message);

  readonly dismiss = (id: number) => this.shown.set(this.shown.get().filter((one) => one.id !== id));

  /** The same message again replaces the first one. Returns the id for `dismiss`. */
  private push(kind: NotificationKind, title: string, message?: string): number {
    const id = ++this.lastId;
    const others = this.shown.get().filter((one) => one.kind !== kind || one.title !== title || one.message !== message);
    this.shown.set([...others, { id, kind, title, message }]);
    return id;
  }
}
