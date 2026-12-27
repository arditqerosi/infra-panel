import type { FormEvent, ReactNode } from "react";
import { Button } from "@/components/Button";
import { Notice } from "@/components/infra/bits";

interface Props {
  /** The fields, and the buttons when there is no `submitText`. */
  children: ReactNode;
  onSubmit: () => void;
  /** Layout of the fields. */
  className?: string;
  /** What went wrong, shown under the fields. */
  error?: string | null;
  /** Adds the usual row of buttons: save, and cancel with `onCancel`. */
  submitText?: string;
  busyText?: string;
  busy?: boolean;
  onCancel?: () => void;
}

/** Every form of the app: Enter submits it, and the page is not loaded again. */
export function Form({ children, onSubmit, className = "space-y-5", error, submitText, busyText = submitText, busy = false, onCancel }: Props) {
  function submit(event: FormEvent) {
    event.preventDefault();
    onSubmit();
  }

  return (
    <form onSubmit={submit} className={className}>
      {children}
      {error && <Notice kind="error">{error}</Notice>}
      {submitText && (
        <div className="flex gap-3 pt-4">
          <Button type="submit" loading={busy} className="flex-1 px-6 py-3">
            {busy ? busyText : submitText}
          </Button>
          {onCancel && (
            <Button type="button" variant="secondary" onClick={onCancel} className="px-6 py-3">
              Cancel
            </Button>
          )}
        </div>
      )}
    </form>
  );
}
