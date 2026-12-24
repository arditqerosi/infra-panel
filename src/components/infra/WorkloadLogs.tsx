import { useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api } from "@/api";
import { Button } from "@/components/Button";
import { SearchInput } from "@/components/SearchInput";
import { Notice } from "@/components/infra/bits";
import type { Instance, LogBatch, Scope } from "@/types";

interface Props {
  scope: Scope;
  name: string;
  instances: Instance[];
}

interface Line {
  id: number;
  source: string;
  text: string;
}

const MAX_LINES = 10000;
/** Each followed container is one open connection to the cluster. */
const MAX_STREAMS = 20;
const COLORS = ["#7aa2f7", "#9ece6a", "#e0af68", "#bb9af7", "#7dcfff", "#f7768e", "#73daca", "#ff9e64"];

/** One log of every container of a workload, in the order the lines arrive. */
export function WorkloadLogs({ scope, name, instances }: Props) {
  const [lines, setLines] = useState<Line[]>([]);
  const [ended, setEnded] = useState<Record<string, string>>({});
  const [filter, setFilter] = useState("");
  const [follow, setFollow] = useState(true);
  const [saveError, setSaveError] = useState<string | null>(null);
  const box = useRef<HTMLDivElement>(null);
  const nextId = useRef(0);
  const streams = useRef(new Map<string, () => void>());

  const sources = useMemo(
    () =>
      instances.flatMap((instance) =>
        (scope.kind === "cluster" ? instance.containers : instance.containers.slice(0, 1)).map((container) => ({
          key: instance.containers.length > 1 ? `${instance.name}/${container.name}` : instance.name,
          instance: instance.name,
          namespace: instance.namespace || undefined,
          container: scope.kind === "cluster" ? container.name : undefined,
        })),
      ),
    [instances, scope.kind],
  );
  const followed = sources.slice(0, MAX_STREAMS);
  const followedKeys = followed.map((source) => source.key).join("\n");

  // Pods come and go while this is open: only what changed is started or stopped.
  useEffect(() => {
    for (const source of followed) {
      if (streams.current.has(source.key)) continue;
      const sessionId = crypto.randomUUID();
      let stopped = false;
      const listener = listen<LogBatch>(`runtime-log:${sessionId}`, ({ payload }) => {
        if (stopped) return;
        if (payload.lines.length > 0) {
          const added = payload.lines.map((text) => ({ id: nextId.current++, source: source.key, text }));
          setLines((old) => [...old, ...added].slice(-MAX_LINES));
        }
        if (payload.done) setEnded((old) => ({ ...old, [source.key]: payload.error ?? "the log ended" }));
      });
      listener
        .then(() => {
          if (stopped) return;
          const { instance, namespace, container } = source;
          return api.logsStart(scope, sessionId, { instance, namespace, container, tail: 200, previous: false });
        })
        .catch((e) => !stopped && setEnded((old) => ({ ...old, [source.key]: String(e) })));
      streams.current.set(source.key, () => {
        stopped = true;
        listener.then((stop) => stop());
        api.logsStop(sessionId).catch(() => {});
      });
    }
    const wanted = new Set(followed.map((source) => source.key));
    for (const [key, stop] of streams.current) {
      if (wanted.has(key)) continue;
      stop();
      streams.current.delete(key);
    }
  }, [followedKeys]);

  useEffect(() => {
    const running = streams.current;
    return () => {
      running.forEach((stop) => stop());
      running.clear();
    };
  }, []);

  useEffect(() => {
    if (follow && box.current) box.current.scrollTop = box.current.scrollHeight;
  }, [lines, follow]);

  const color = (source: string) => {
    const index = sources.findIndex((s) => s.key === source);
    return index < 0 ? "#787c99" : COLORS[index % COLORS.length];
  };
  const text = filter.toLowerCase();
  const shown = text ? lines.filter((line) => `${line.source} ${line.text}`.toLowerCase().includes(text)) : lines;

  async function save() {
    setSaveError(null);
    try {
      await api.saveTextFile(`${name}.log`, shown.map((line) => `[${line.source}] ${line.text}\n`).join(""));
    } catch (e) {
      setSaveError(String(e));
    }
  }

  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center gap-2">
        <SearchInput className="w-64" placeholder="Filter lines or pods" value={filter} onChange={setFilter} />
        <Button size="sm" variant="secondary" active={follow} onClick={() => setFollow(!follow)}>
          Follow
        </Button>
        <Button size="sm" variant="secondary" disabled={shown.length === 0} onClick={save}>
          Download
        </Button>
        <span className="text-xs text-gray-500 dark:text-gray-400 ml-auto">
          {shown.length} lines · {followed.length} of {sources.length} containers
        </span>
      </div>
      {saveError && <Notice kind="error">{saveError}</Notice>}
      <div
        ref={box}
        className="h-[60vh] overflow-auto rounded-xl p-3 font-mono text-xs leading-5 whitespace-pre-wrap break-all"
        style={{ backgroundColor: "#1a1b26", color: "#a9b1d6" }}
      >
        {shown.map((line) => (
          <div key={line.id}>
            <span style={{ color: color(line.source) }}>{line.source}</span> {line.text}
          </div>
        ))}
      </div>
      {Object.keys(ended).length > 0 && (
        <Notice kind="warning">
          {Object.entries(ended)
            .map(([source, reason]) => `${source}: ${reason}`)
            .join("\n")}
        </Notice>
      )}
    </div>
  );
}
