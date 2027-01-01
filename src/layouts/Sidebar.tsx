import { ReactNode, useEffect, useState } from "react";
import { NavLink, useLocation } from "react-router-dom";
import { useService } from "@/di";
import { AppService } from "@/services/app.service";
import { EnvFilesService } from "@/services/env-files.service";
import { GitopsService } from "@/services/gitops.service";
import { ServerService } from "@/services/server.service";
import { Button } from "@/components/Button";
import { Icon, IconTile, type Kind } from "@/components/Icon";
import { Logo } from "@/components/Logo";
import { useCachedList } from "@/lib/cachedList";
import { withProjects } from "@/lib/clusterProjects";
import { isMac } from "@/lib/platform";
import { clusterMenu } from "@/pages/cluster/tabs";
import { useStore } from "@/lib/store";
import type { Cluster } from "@/types";

const UPDATE_CHECK_EVERY = 6 * 60 * 60 * 1000;

const active = "bg-soft text-softink font-semibold";

function Section({ to, icon, children }: { to: string; icon: Kind; children: ReactNode }) {
  return (
    <NavLink
      to={to}
      end
      className={({ isActive }) =>
        `flex min-h-10 items-center gap-2.5 rounded-full pl-1.5 pr-3.5 text-sm font-semibold transition-colors duration-200 ${isActive ? active : "text-ink hover:bg-soft"}`
      }
    >
      <IconTile name={icon} size="sm" />
      {children}
    </NavLink>
  );
}

/** A server, a cluster, one of its projects, or a screen of what is open. */
function Entry({ to, end = false, nested = false, project = false, children }: { to: string; end?: boolean; nested?: boolean; project?: boolean; children: string }) {
  return (
    <NavLink
      to={to}
      end={end}
      title={children}
      className={({ isActive }) =>
        `flex min-h-8 items-center rounded-full pr-3 text-sm transition-colors duration-200 ${nested ? "ml-9 pl-4" : "pl-11"} ${isActive ? active : `${project ? "font-medium text-ink" : "text-muted"} hover:bg-soft hover:text-softink`}`
      }
    >
      <span className="truncate">{children}</span>
    </NavLink>
  );
}

/** A cluster or one of its projects, with its screens while it is open. Its name then closes and opens that list. */
function ClusterEntry({ cluster, clusters }: { cluster: Cluster; clusters: Cluster[] }) {
  const { pathname } = useLocation();
  const tools = useStore(useService(GitopsService).tools);
  const withSecrets = useStore(useService(EnvFilesService).named);
  const root = `/clusters/${cluster.id}`;
  const open = pathname === root || pathname.startsWith(`${root}/`);
  const nested = !!cluster.part_of;
  const [closed, setClosed] = useState(false);
  const { main, more } = clusterMenu(cluster, clusters, tools[cluster.id], withSecrets[cluster.id]);
  const inMore = more.some(([path]) => pathname === `${root}/${path}` || pathname.startsWith(`${root}/${path}/`));
  const [showMore, setShowMore] = useState(inMore);
  // Going to another screen, here or elsewhere, shows the list again, and where in it that screen is.
  useEffect(() => {
    setClosed(false);
    if (inMore) setShowMore(true);
  }, [pathname, inMore]);
  const entry = ([path, name]: (typeof main)[number]) => (
    <Entry key={path} nested end={path === ""} to={path ? `${root}/${path}` : root}>
      {name}
    </Entry>
  );
  return (
    <div className={`flex flex-col gap-0.5 ${nested ? "mt-1" : ""}`}>
      {open ? (
        <Button
          variant="plain"
          onClick={() => setClosed(!closed)}
          aria-expanded={!closed}
          title={cluster.name}
          className={`flex min-h-8 items-center rounded-full pr-3 text-left text-sm transition-colors duration-200 ${nested ? "ml-9 pl-4" : "pl-11"} ${closed ? active : "font-semibold text-ink hover:bg-soft"}`}
        >
          <span className="truncate">{cluster.name}</span>
        </Button>
      ) : (
        <Entry nested={nested} project={nested} to={root}>
          {cluster.name}
        </Entry>
      )}
      {open && !closed && (
        <div className={`flex flex-col gap-0.5 ${nested ? "ml-4" : ""}`}>
          {main.map(entry)}
          {more.length > 0 && (
            <Button
              variant="plain"
              onClick={() => setShowMore(!showMore)}
              aria-expanded={showMore}
              className={`ml-9 flex min-h-8 items-center rounded-full pl-4 pr-3 text-left text-sm transition-colors duration-200 ${inMore && !showMore ? active : "text-muted hover:bg-soft hover:text-softink"}`}
            >
              {showMore ? "Less" : "More"}
            </Button>
          )}
          {showMore && more.map(entry)}
        </div>
      )}
    </div>
  );
}

interface Props {
  clusters: Cluster[];
  dark: boolean;
  onToggleTheme: () => void;
  onSearch: () => void;
}

export function Sidebar({ clusters, dark, onToggleTheme, onSearch }: Props) {
  const appService = useService(AppService);
  const serverService = useService(ServerService);
  const { items: servers } = useCachedList(serverService.servers);
  const { found: update } = useStore(appService.updates);

  useEffect(() => {
    // Quiet when it fails: being offline is not worth a message here.
    const check = () => appService.checkUpdate().catch(() => {});
    check();
    const timer = setInterval(check, UPDATE_CHECK_EVERY);
    return () => clearInterval(timer);
  }, []);

  return (
    <div className="flex min-h-full flex-col gap-4 px-2 py-4">
      <p className="flex items-center gap-2.5 px-3.5 text-lg font-bold tracking-tight text-ink">
        <Logo />
        Deployment
      </p>
      <Button
        variant="plain"
        onClick={onSearch}
        className="flex min-h-10 items-center gap-3 rounded-full bg-sheet px-3.5 text-sm text-muted hover:text-ink"
      >
        <Icon name="search" />
        <span className="flex-1 text-left">Jump to</span>
        <kbd className="font-sans text-xs">{isMac ? "Cmd F" : "Ctrl F"}</kbd>
      </Button>

      <nav aria-label="Main" className="flex flex-col gap-4">
        <div className="flex flex-col gap-0.5">
          <Section to="/clusters" icon="clusters">
            Clusters
          </Section>
          {withProjects(clusters)
            .flatMap(({ cluster, projects }) => [cluster, ...projects])
            .map((entry) => (
              <ClusterEntry key={entry.id} cluster={entry} clusters={clusters} />
            ))}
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
          <Section to="/vpn" icon="vpn">
            VPN
          </Section>
          <Section to="/git" icon="git">
            Git accounts
          </Section>
          <Section to="/websites" icon="sites">
            Websites
          </Section>
          <Section to="/expiry" icon="expiry">
            Expiry dates
          </Section>
          <Section to="/settings" icon="settings">
            Settings
            {update && <span className="ml-auto rounded-full bg-accent px-2 py-0.5 text-xs text-onaccent">Update</span>}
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
