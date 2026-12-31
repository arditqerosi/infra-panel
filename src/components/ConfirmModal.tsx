import type { ReactNode } from "react";
import { createPortal } from "react-dom";
import { Button } from "@/components/Button";
import { Card } from "@/components/Card";

interface Props {
  open: boolean;
  title: string;
  message: string;
  /** Under the message, such as a notice. */
  children?: ReactNode;
  confirmText?: string;
  cancelText?: string;
  onConfirm: () => void;
  onCancel: () => void;
  danger?: boolean;
}

export function ConfirmModal({
  open,
  title,
  message,
  children,
  confirmText = "Confirm",
  cancelText = "Cancel",
  onConfirm,
  onCancel,
  danger = false,
}: Props) {
  if (!open) return null;

  return createPortal(
    <div className="fixed inset-0 z-50 flex items-center justify-center">
      <div
        className="absolute inset-0 bg-black/40"
        onClick={onCancel}
      />
      <Card className="relative p-6 max-w-md w-full mx-4 shadow-2xl">
        <h3 className="text-lg font-semibold text-ink mb-2">
          {title}
        </h3>
        <p className="text-muted mb-6 break-words">{message}</p>
        {children && <div className="mb-6">{children}</div>}
        <div className="flex gap-3 justify-end">
          <Button variant="secondary" onClick={onCancel}>
            {cancelText}
          </Button>
          <Button variant={danger ? "danger" : "primary"} onClick={onConfirm}>
            {confirmText}
          </Button>
        </div>
      </Card>
    </div>,
    document.body,
  );
}
