import { useEffect, useRef, useState } from "react";
import { IBackend, useService } from "@/di";
import { Button } from "@/components/Button";

interface DeployLogEvent {
  deployment_id: string;
  line: string;
  done: boolean;
  success: boolean;
}

interface Props {
  deploymentId: string;
  onClose: () => void;
}

export function DeployLogModal({ deploymentId, onClose }: Props) {
  const backend = useService(IBackend);
  const [lines, setLines] = useState<string[]>([]);
  const [done, setDone] = useState(false);
  const [success, setSuccess] = useState(false);
  const bottomRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const unlisten = backend.listen<DeployLogEvent>("deploy-log", (event) => {
      if (event.payload.deployment_id !== deploymentId) return;

      if (event.payload.line) {
        setLines((prev) => [...prev, event.payload.line]);
      }

      if (event.payload.done) {
        setDone(true);
        setSuccess(event.payload.success);
      }
    });

    return () => {
      unlisten.then((fn) => fn());
    };
  }, [deploymentId]);

  useEffect(() => {
    bottomRef.current?.scrollIntoView({ behavior: "smooth" });
  }, [lines]);

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 backdrop-blur-sm">
      <div className="w-full max-w-3xl mx-4 rounded-3xl bg-[#08161c] shadow-2xl flex flex-col overflow-hidden" style={{ maxHeight: "80vh" }}>
        <div className="flex items-center justify-between px-5 py-4 border-b border-white/10">
          <div className="flex items-center gap-3">
            <span className="text-sm font-semibold text-white">Deploy Log</span>
            {!done && (
              <span className="flex items-center gap-1.5 text-xs text-yellow-400">
                <span className="w-2 h-2 rounded-full bg-yellow-400 animate-pulse" />
                Running
              </span>
            )}
            {done && success && (
              <span className="flex items-center gap-1.5 text-xs text-emerald-400">
                <span className="w-2 h-2 rounded-full bg-emerald-400" />
                Success
              </span>
            )}
            {done && !success && (
              <span className="flex items-center gap-1.5 text-xs text-red-400">
                <span className="w-2 h-2 rounded-full bg-red-400" />
                Failed
              </span>
            )}
          </div>
          {done && (
            <Button variant="secondary" size="sm" onClick={onClose}>
              Close
            </Button>
          )}
        </div>

        <div className="flex-1 overflow-y-auto p-4 font-mono text-xs text-gray-200 bg-black/20 space-y-0.5">
          {lines.map((line, i) => (
            <div key={i} className="whitespace-pre-wrap leading-5">
              {line}
            </div>
          ))}
          {!done && lines.length === 0 && (
            <div className="text-gray-500">Connecting...</div>
          )}
          <div ref={bottomRef} />
        </div>
      </div>
    </div>
  );
}
