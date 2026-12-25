import { ReactNode } from "react";
import { createPortal } from "react-dom";
import { Button } from "@/components/Button";

interface Props {
  title: string;
  onClose: () => void;
  children: ReactNode;
  wide?: boolean;
}

export function Modal({ title, onClose, children, wide = false }: Props) {
  // At page level: a parent with a blur would otherwise become what "fixed" is measured from,
  // and Enter in a field would submit the form around the dialog.
  return createPortal(
    <div className="fixed inset-0 z-50 flex items-center justify-center p-2 sm:p-6">
      <div className="absolute inset-0 bg-black/40" onClick={onClose} />
      <div
        className={`relative bg-sheet rounded-3xl shadow-2xl w-full ${wide ? "max-w-6xl" : "max-w-lg"} max-h-[90vh] flex flex-col`}
      >
        <div className="px-5 py-3 border-b border-line flex items-center justify-between gap-4">
          <h3 className="font-semibold text-ink truncate">{title}</h3>
          <Button variant="secondary" size="sm" onClick={onClose}>
            Close
          </Button>
        </div>
        <div className="p-3 sm:p-5 overflow-auto">{children}</div>
      </div>
    </div>,
    document.body,
  );
}
