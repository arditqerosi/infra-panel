export type NotificationKind = "success" | "warning" | "error";

export interface AppNotification {
  id: number;
  kind: NotificationKind;
  title: string;
  message?: string;
}
