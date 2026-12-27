import { useEffect, useRef, useState } from "react";
import { IBackend, useService } from "@/di";
import { SessionService } from "@/services/session.service";
import { Button } from "@/components/Button";
import { codeColors } from "@/components/CodeArea";
import { SearchInput } from "@/components/SearchInput";
import { Notice } from "@/components/infra/bits";
import type { LogBatch, Scope } from "@/types";

interface Props {
  scope: Scope;
  instance: string;
  namespace?: string;
  containers: string[];
}

const MAX_LINES = 5000;

/** Follows one container's log. Pushed by the backend as it is written; nothing is polled. */
export function LogViewer({ scope, instance, namespace, containers }: Props) {
  const backend = useService(IBackend);
  const sessionService = useService(SessionService);
  const [container, setContainer] = useState(containers[0]);
  const [previous, setPrevious] = useState(false);
  const [lines, setLines] = useState<string[]>([]);
  const [filter, setFilter] = useState("");
  const [ended, setEnded] = useState<string | null>(null);
  const [follow, setFollow] = useState(true);
  const box = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const sessionId = crypto.randomUUID();
    let cancelled = false;
    setLines([]);
    setEnded(null);

    const stopListening = backend.listen<LogBatch>(`runtime-log:${sessionId}`, ({ payload }) => {
      if (cancelled) return;
      if (payload.lines.length > 0) {
        setLines((old) => [...old, ...payload.lines].slice(-MAX_LINES));
      }
      if (payload.done) setEnded(payload.error ?? "The log ended.");
    });
    stopListening
      .then(() => sessionService.logsStart(scope, sessionId, { instance, namespace, container, tail: 500, previous }))
      .catch((e) => !cancelled && setEnded(String(e)));

    return () => {
      cancelled = true;
      stopListening.then((stop) => stop());
      sessionService.logsStop(sessionId).catch(() => {});
    };
  }, [scope.kind, scope.id, instance, namespace, container, previous]);

  useEffect(() => {
    if (follow && box.current) box.current.scrollTop = box.current.scrollHeight;
  }, [lines, follow]);

  const shown = filter ? lines.filter((line) => line.toLowerCase().includes(filter.toLowerCase())) : lines;

  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center gap-2">
        {containers.length > 1 &&
          containers.map((name) => (
            <Button key={name} size="sm" variant="secondary" active={name === container} onClick={() => setContainer(name)}>
              {name}
            </Button>
          ))}
        <SearchInput className="w-64" placeholder="Filter lines" value={filter} onChange={setFilter} />
        <Button size="sm" variant="secondary" active={previous} onClick={() => setPrevious(!previous)} title="The log of the container before its last restart">
          Previous run
        </Button>
        <Button size="sm" variant="secondary" active={follow} onClick={() => setFollow(!follow)}>
          Follow
        </Button>
        <span className="text-xs text-muted ml-auto">{shown.length} lines</span>
      </div>
      <div
        ref={box}
        className="h-[60vh] overflow-auto rounded-2xl p-4 font-mono text-xs leading-5 whitespace-pre-wrap break-all"
        style={codeColors}
      >
        {shown.map((line, index) => (
          <div key={index}>{line}</div>
        ))}
      </div>
      {ended && <Notice kind="warning">{ended}</Notice>}
    </div>
  );
}
