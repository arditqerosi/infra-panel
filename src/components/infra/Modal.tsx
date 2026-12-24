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
    <div className="fixed inset-0 z-50 flex items-center justify-center p-6">
      <div className="absolute inset-0 bg-black/50 backdrop-blur-sm" onClick={onClose} />
      <div
        className={`relative glass rounded-2xl shadow-2xl w-full ${wide ? "max-w-6xl" : "max-w-lg"} max-h-[90vh] flex flex-col`}
      >
        <div className="px-5 py-3 border-b border-white/10 flex items-center justify-between gap-4">
          <h3 className="font-semibold text-gray-800 dark:text-white truncate">{title}</h3>
          <Button variant="secondary" size="sm" onClick={onClose}>
            Close
          </Button>
        </div>
        <div className="p-5 overflow-auto">{children}</div>
      </div>
    </div>,
    document.body,
  );
}
