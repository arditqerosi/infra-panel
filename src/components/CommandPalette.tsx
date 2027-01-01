import { Dispatch, SetStateAction, useEffect, useMemo, useRef, useState } from "react";
import { useNavigate } from "react-router-dom";
import { useService } from "@/di";
import { ClusterService } from "@/services/cluster.service";
import { CommandService } from "@/services/command.service";
import { EnvFilesService } from "@/services/env-files.service";
import { GitopsService } from "@/services/gitops.service";
import { ServerService } from "@/services/server.service";
import { RunCommandModal } from "@/components/RunCommandModal";
import { SearchInput } from "@/components/SearchInput";
import { useCachedList } from "@/lib/cachedList";
import { knownWorkloads, type KnownWorkload } from "@/lib/knownWorkloads";
import { isMac } from "@/lib/platform";
import { useStore } from "@/lib/store";
import { clusterTabs } from "@/pages/cluster/tabs";
import type { SavedCommand } from "@/types";

interface Item {
  id: string;
  group: string;
  label: string;
  run: () => void;
}

const MAX_SHOWN = 12;

/** Every typed word must appear somewhere in the item. */
function matches(item: Item, words: string[]): boolean {
  const text = `${item.group} ${item.label}`.toLowerCase();
  return words.every((word) => text.includes(word));
}

interface Props {
  open: boolean;
  setOpen: Dispatch<SetStateAction<boolean>>;
  onToggleTheme: () => void;
}

/** Cmd+F / Ctrl+F: go to a server, a cluster, one of its screens or a workload, or run a saved command. */
export function CommandPalette({ open, setOpen, onToggleTheme }: Props) {
  const clusterService = useService(ClusterService);
  const commandService = useService(CommandService);
  const serverService = useService(ServerService);
  const tools = useStore(useService(GitopsService).tools);
  const withSecrets = useStore(useService(EnvFilesService).named);
  const navigate = useNavigate();
  const [search, setSearch] = useState("");
  const [active, setActive] = useState(0);
  const { items: servers } = useCachedList(serverService.servers);
  const { items: clusters } = useCachedList(clusterService.clusters);
  const [workloads, setWorkloads] = useState<KnownWorkload[]>([]);
  const [commands, setCommands] = useState<SavedCommand[]>([]);
  const [running, setRunning] = useState<SavedCommand | null>(null);
  const box = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      // On macOS, Ctrl+F moves the cursor forward in text fields, so only Cmd+F counts there.
      const modifier = isMac ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
      if (modifier && !event.shiftKey && !event.altKey && event.key.toLowerCase() === "f") {
        // Ctrl+F belongs to the shell while a terminal has the focus.
        const inTerminal = (event.target as HTMLElement | null)?.closest?.(".xterm");
        if (inTerminal && !event.metaKey) return;
        event.preventDefault();
        setOpen((now) => !now);
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [setOpen]);

  useEffect(() => {
    if (!open) return;
    setSearch("");
    setActive(0);
    setWorkloads(knownWorkloads());
    commandService.listSavedCommands().then(setCommands).catch(() => {});
    box.current?.querySelector("input")?.focus();
  }, [open]);

  const items = useMemo<Item[]>(() => {
    const go = (group: string, label: string, path: string): Item => ({
      id: `${path}|${label}`,
      group,
      label,
      run: () => navigate(path),
    });
    const serverName = new Map(servers.map((s) => [s.id, s.name]));
    const clusterName = new Map(clusters.map((c) => [c.id, c.name]));
    return [
      go("Go to", "Servers", "/servers"),
      go("Go to", "Clusters", "/clusters"),
      go("Go to", "DNS", "/dns"),
      go("Go to", "VPN", "/vpn"),
      go("Go to", "Git accounts", "/git"),
      go("Go to", "Websites", "/websites"),
      go("Go to", "Expiry dates", "/expiry"),
      go("Go to", "Settings", "/settings"),
      go("Action", "Add a server", "/servers/add"),
      go("Action", "Add a cluster", "/clusters/add"),
      go("Action", "Add a VPN gateway", "/vpn/add"),
      { id: "theme", group: "Action", label: "Switch light and dark mode", run: onToggleTheme },
      ...servers.map((s) => go("Server", s.name, `/servers/${s.id}`)),
      ...clusters.flatMap((c) =>
        clusterTabs(c, clusters, tools[c.id], withSecrets[c.id]).map(([path, tab]) => go(c.part_of ? "Project" : "Cluster", `${c.name} · ${tab}`, `/clusters/${c.id}${path && `/${path}`}`)),
      ),
      ...workloads
        .filter((w) => clusterName.has(w.clusterId))
        .map((w) =>
          go(
            "Workload",
            `${clusterName.get(w.clusterId)} · ${w.label}`,
            `/clusters/${w.clusterId}/workloads?open=${encodeURIComponent(w.id)}`,
          ),
        ),
      // Last, so that Enter on a server's name opens the server.
      ...commands.map((saved) => ({
        id: `command|${saved.id}`,
        group: "Run",
        label: `${serverName.get(saved.server_id) ?? ""} · ${saved.name}`,
        run: () => setRunning(saved),
      })),
    ];
  }, [servers, clusters, tools, withSecrets, workloads, commands, navigate, onToggleTheme]);

  if (!open) {
    // Always asks: one Enter too many in the search must not run something on a server.
    return running ? (
      <RunCommandModal
        ask
        saved={running}
        serverName={servers.find((s) => s.id === running.server_id)?.name ?? "the server"}
        onClose={() => setRunning(null)}
      />
    ) : null;
  }

  const words = search.toLowerCase().split(/\s+/).filter(Boolean);
  const found = items.filter((item) => matches(item, words));
  const shown = found.slice(0, MAX_SHOWN);

  function choose(item?: Item) {
    if (!item) return;
    setOpen(false);
    item.run();
  }

  function onKeyDown(event: React.KeyboardEvent) {
    if (event.key === "Escape") setOpen(false);
    else if (event.key === "ArrowDown") setActive((index) => Math.min(shown.length - 1, index + 1));
    else if (event.key === "ArrowUp") setActive((index) => Math.max(0, index - 1));
    else if (event.key === "Enter") choose(shown[active]);
    else return;
    event.preventDefault();
  }

  return (
    <div className="fixed inset-0 z-[60] flex items-start justify-center pt-[15vh] p-6">
      <div className="absolute inset-0 bg-black/40" onClick={() => setOpen(false)} />
      <div ref={box} onKeyDown={onKeyDown} className="relative bg-sheet rounded-3xl shadow-2xl w-full max-w-xl p-3">
        <SearchInput
          placeholder="Go to a server, cluster or workload"
          value={search}
          onChange={(text) => {
            setSearch(text);
            setActive(0);
          }}
        />
        <ul role="listbox" className="mt-2">
          {shown.map((item, index) => (
            <li
              key={item.id}
              role="option"
              aria-selected={index === active}
              onMouseEnter={() => setActive(index)}
              onClick={() => choose(item)}
              className={`px-3 py-2 rounded-full text-sm cursor-pointer flex gap-3 ${
                index === active ? "bg-accent text-onaccent" : "text-ink"
              }`}
            >
              <span className="w-20 shrink-0 opacity-60">{item.group}</span>
              <span className="truncate">{item.label}</span>
            </li>
          ))}
          {shown.length === 0 && <li className="px-3 py-2 text-sm text-muted">Nothing matches.</li>}
        </ul>
        {found.length > shown.length && (
          <p className="px-3 pt-1 text-xs text-muted">{found.length - shown.length} more. Keep typing.</p>
        )}
      </div>
    </div>
  );
}
