import { ReactNode, useCallback, useEffect, useState } from "react";
import { useLocation, useNavigate } from "react-router-dom";
import { IBackend, useService } from "@/di";
import { ClusterService } from "@/services/cluster.service";
import { ServerService } from "@/services/server.service";
import { Button } from "@/components/Button";
import { CommandPalette } from "@/components/CommandPalette";
import { Notifications } from "@/components/Notifications";
import { Sidebar } from "@/layouts/Sidebar";
import { useCachedList } from "@/lib/cachedList";

interface Props {
  child: ReactNode;
}

export function MainLayout({ child }: Props) {
  const backend = useService(IBackend);
  const clusterService = useService(ClusterService);
  const serverService = useService(ServerService);
  const { pathname } = useLocation();
  const navigate = useNavigate();
  const { items: clusters } = useCachedList(clusterService.clusters);
  const [searching, setSearching] = useState(false);
  /** The sidebar on a narrow window, where it slides over the page. */
  const [menu, setMenu] = useState(false);
  const [dark, setDark] = useState(() => {
    if (typeof window !== "undefined") {
      return window.matchMedia("(prefers-color-scheme: dark)").matches;
    }
    return false;
  });

  useEffect(() => {
    document.documentElement.classList.toggle("dark", dark);
  }, [dark]);

  const toggleTheme = useCallback(() => setDark((now) => !now), []);

  useEffect(() => {
    setMenu(false);
    // Writes reload the lists themselves. This finds what the backend changed on its own.
    serverService.servers.reload();
    clusterService.clusters.reload();
  }, [pathname]);

  useEffect(() => {
    if (!menu) return;
    const onKey = (event: KeyboardEvent) => event.key === "Escape" && setMenu(false);
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [menu]);

  // An entry of the menu bar icon was chosen.
  useEffect(() => {
    const unlisten = backend.listen<string>("go-to", (event) => navigate(event.payload));
    return () => {
      unlisten.then((stop) => stop());
    };
  }, [navigate]);

  const openCluster = clusters.find(({ id }) => pathname === `/clusters/${id}` || pathname.startsWith(`/clusters/${id}/`));
  const production = openCluster?.environment === "production";

  // The breakpoint is CSS only: a terminal refits on the window's resize event, and by then
  // the layout must already have its new width.
  return (
    <div className="min-h-screen bg-ground lg:flex">
      <CommandPalette open={searching} setOpen={setSearching} onToggleTheme={toggleTheme} />
      <Notifications />

      <div className="sticky top-0 z-30 flex items-center gap-2 bg-ground px-3 py-2 lg:hidden">
        <Button variant="plain" aria-expanded={menu} onClick={() => setMenu(true)} className="flex min-h-10 items-center gap-2.5 rounded-full px-3 text-sm text-ink hover:bg-soft">
          <svg aria-hidden="true" className="h-5 w-5" fill="none" stroke="currentColor" strokeWidth={2} strokeLinecap="round" viewBox="0 0 24 24">
            <path d="M4 7h16M4 12h16M4 17h16" />
          </svg>
          Menu
        </Button>
        <span className="truncate text-sm font-semibold text-ink">{openCluster?.name}</span>
      </div>

      {menu && <div className="fixed inset-0 z-40 bg-black/40 lg:hidden" onClick={() => setMenu(false)} />}
      <aside
        className={`fixed inset-y-0 left-0 z-40 w-64 shrink-0 overflow-y-auto bg-ground transition-[translate,visibility] duration-200 motion-reduce:transition-none lg:visible lg:sticky lg:top-0 lg:z-auto lg:h-screen lg:w-60 lg:translate-x-0 ${
          menu ? "translate-x-0" : "invisible -translate-x-full"
        }`}
      >
        <Sidebar
          clusters={clusters}
          dark={dark}
          onToggleTheme={toggleTheme}
          onSearch={() => {
            setMenu(false);
            setSearching(true);
          }}
        />
      </aside>

      {/* min-w-0: without it a terminal or a wide table would stop the page from getting narrower. */}
      <div className="min-w-0 flex-1 px-2 pb-2 lg:py-3 lg:pl-0 lg:pr-3">
        <main
          className={`min-h-[calc(100vh-4rem)] rounded-3xl border-2 bg-sheet shadow-lift p-4 sm:p-6 lg:min-h-[calc(100vh-1.5rem)] lg:p-9 ${
            production ? "border-prod" : "border-transparent"
          }`}
        >
          <div className="mx-auto max-w-[1400px]">{child}</div>
        </main>
      </div>
    </div>
  );
}
