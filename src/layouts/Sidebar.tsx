import { ReactNode, useEffect, useState } from "react";
import { NavLink, useLocation } from "react-router-dom";
import { api } from "@/api";
import { Button } from "@/components/Button";
import { onInventoryChanged } from "@/lib/inventory";
import { CLUSTER_TABS } from "@/pages/cluster/tabs";
import type { Cluster, Server } from "@/types";

const ICONS = {
  search: "M20 20l-4.5-4.5M17 11a6 6 0 11-12 0 6 6 0 0112 0z",
  clusters: "M12 3l8 4.5v9L12 21l-8-4.5v-9zM4 7.5l8 4.5 8-4.5M12 12v9",
  servers:
    "M6.5 4h11A2.5 2.5 0 0120 6.5v2a2.5 2.5 0 01-2.5 2.5h-11A2.5 2.5 0 014 8.5v-2A2.5 2.5 0 016.5 4zM6.5 13h11a2.5 2.5 0 012.5 2.5v2a2.5 2.5 0 01-2.5 2.5h-11A2.5 2.5 0 014 17.5v-2A2.5 2.5 0 016.5 13zM8 7.5h.01M8 16.5h.01",
  dns: "M20.5 12a8.5 8.5 0 11-17 0 8.5 8.5 0 0117 0zM3.5 12h17M12 3.5c4.5 5 4.5 12 0 17c-4.5-5-4.5-12 0-17",
  git: "M7 8.2v7.6M17 11.2c0 3-4 3-8 4.8M9.2 6a2.2 2.2 0 11-4.4 0 2.2 2.2 0 014.4 0zM9.2 18a2.2 2.2 0 11-4.4 0 2.2 2.2 0 014.4 0zM19.2 9a2.2 2.2 0 11-4.4 0 2.2 2.2 0 014.4 0z",
  moon: "M19.5 14.5A8 8 0 019.5 4.5a8 8 0 1010 10z",
  sun: "M16 12a4 4 0 11-8 0 4 4 0 018 0zM12 3v1.5M12 19.5V21M3 12h1.5M19.5 12H21M5.6 5.6l1 1M17.4 17.4l1 1M5.6 18.4l1-1M17.4 6.6l1-1",
} as const;

function Icon({ name }: { name: keyof typeof ICONS }) {
  return (
    <svg aria-hidden="true" className="h-[18px] w-[18px] shrink-0" fill="none" stroke="currentColor" strokeWidth={1.7} strokeLinecap="round" strokeLinejoin="round" viewBox="0 0 24 24">
      <path d={ICONS[name]} />
    </svg>
  );
}

const active = "bg-soft text-softink font-semibold";

function Section({ to, icon, children }: { to: string; icon: keyof typeof ICONS; children: ReactNode }) {
  return (
    <NavLink
      to={to}
      end
      className={({ isActive }) =>
        `flex min-h-10 items-center gap-3 rounded-full px-3.5 text-sm font-semibold transition-colors duration-200 ${isActive ? active : "text-ink hover:bg-soft"}`
      }
    >
      <Icon name={icon} />
      {children}
    </NavLink>
  );
}

/** A server, a cluster, or a screen of the open cluster. */
function Entry({ to, end = false, nested = false, children }: { to: string; end?: boolean; nested?: boolean; children: string }) {
  return (
    <NavLink
      to={to}
      end={end}
      title={children}
      className={({ isActive }) =>
        `flex min-h-8 items-center rounded-full pr-3 text-sm transition-colors duration-200 ${nested ? "ml-9 pl-4" : "pl-11"} ${isActive ? active : "text-muted hover:bg-soft hover:text-softink"}`
      }
    >
      <span className="truncate">{children}</span>
    </NavLink>
  );
}

interface Props {
  clusters: Cluster[];
  dark: boolean;
  onToggleTheme: () => void;
  onSearch: () => void;
}

export function Sidebar({ clusters, dark, onToggleTheme, onSearch }: Props) {
  const { pathname } = useLocation();
  const [servers, setServers] = useState<Server[]>([]);

  useEffect(() => {
    const load = () => api.listServers().then(setServers).catch(() => {});
    load();
    return onInventoryChanged(load);
  }, [pathname]);

  return (
    <div className="flex min-h-full flex-col gap-4 px-2 py-4">
      <p className="px-3.5 text-lg font-bold tracking-tight text-ink">Deployment</p>
      <Button
        variant="plain"
        onClick={onSearch}
        className="flex min-h-10 items-center gap-3 rounded-full bg-sheet px-3.5 text-sm text-muted hover:text-ink"
      >
        <Icon name="search" />
        <span className="flex-1 text-left">Jump to</span>
        <kbd className="font-sans text-xs">{navigator.userAgent.includes("Mac") ? "Cmd K" : "Ctrl K"}</kbd>
      </Button>

      <nav aria-label="Main" className="flex flex-col gap-4">
        <div className="flex flex-col gap-0.5">
          <Section to="/clusters" icon="clusters">
            Clusters
          </Section>
          {clusters.map((cluster) => {
            const root = `/clusters/${cluster.id}`;
            const open = pathname === root || pathname.startsWith(`${root}/`);
            return (
              <div key={cluster.id} className="flex flex-col gap-0.5">
                {open ? (
                  <p className="flex min-h-8 items-center pl-11 pr-3 text-sm font-semibold text-ink" title={cluster.name}>
                    <span className="truncate">{cluster.name}</span>
                  </p>
                ) : (
                  <Entry to={root}>{cluster.name}</Entry>
                )}
                {open &&
                  CLUSTER_TABS.map(([path, name]) => (
                    <Entry key={path} nested end={path === ""} to={path ? `${root}/${path}` : root}>
                      {name}
                    </Entry>
                  ))}
              </div>
            );
          })}
        </div>
        <div className="flex flex-col gap-0.5">
          <Section to="/servers" icon="servers">
            Servers
          </Section>
          {servers.map((server) => (
            <Entry key={server.id} to={`/servers/${server.id}`}>
              {server.name}
            </Entry>
          ))}
        </div>
        <div className="flex flex-col gap-0.5">
          <Section to="/dns" icon="dns">
            DNS
          </Section>
          <Section to="/git" icon="git">
            Git accounts
          </Section>
        </div>
      </nav>

      <Button
        variant="plain"
        onClick={onToggleTheme}
        className="mt-auto flex min-h-10 items-center gap-3 rounded-full px-3.5 text-sm text-ink hover:bg-soft"
      >
        <Icon name={dark ? "sun" : "moon"} />
        {dark ? "Light mode" : "Dark mode"}
      </Button>
    </div>
  );
}
