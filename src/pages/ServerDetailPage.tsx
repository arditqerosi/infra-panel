import { useEffect, useState } from "react";
import { useParams, useNavigate } from "react-router-dom";
import { useService } from "@/di";
import { MonitoringService } from "@/services/monitoring.service";
import { ProjectService } from "@/services/project.service";
import { ServerService } from "@/services/server.service";
import type { Server, Project } from "@/types";
import {
  Button,
  Card,
  PageHeader,
  Tabs,
  Spinner,
  TerminalTabs,
  ProjectList,
  AddProjectForm,
  DiscoverProjectsModal,
  CronJobsPanel,
} from "@/components";
import { FilesPanel } from "@/components/FilesPanel";
import { LogSearchPanel } from "@/components/LogSearchPanel";
import { RestartServerButton } from "@/components/RestartServer";
import { SavedCommandsPanel } from "@/components/SavedCommandsPanel";
import { SecurityPanel } from "@/components/SecurityPanel";
import { ServerHistory } from "@/components/ServerHistory";
import { ServerHealthInfo } from "@/components/ServerHealthInfo";
import { VpnPanel } from "@/components/vpn/VpnPanel";
import { ContainersPanel } from "@/components/infra/ContainersPanel";
import { useServerHealth } from "@/lib/useServerHealth";
import { useUrlView } from "@/lib/useUrlView";

const TABS = [
  ["projects", "Projects"],
  ["containers", "Containers"],
  ["logs", "Logs"],
  ["usage", "Usage"],
  ["security", "Security"],
  ["vpn", "VPN"],
  ["files", "Files"],
  ["cron", "Cron jobs"],
  ["commands", "Commands"],
] as const;

/** Keyed by server: a terminal, a file or a form of one server must not stay open under another. */
export function ServerDetailPage() {
  const { id } = useParams<{ id: string }>();
  return <ServerDetail key={id} id={id!} />;
}

function ServerDetail({ id }: { id: string }) {
  const monitoringService = useService(MonitoringService);
  const projectService = useService(ProjectService);
  const serverService = useService(ServerService);
  const navigate = useNavigate();
  const health = useServerHealth()[id];
  const [server, setServer] = useState<Server | null>(null);
  const [loading, setLoading] = useState(true);
  const [projects, setProjects] = useState<Project[]>([]);
  const [showAddForm, setShowAddForm] = useState(false);
  const [showDiscover, setShowDiscover] = useState(false);
  const [tab, setTab] = useUrlView("tab", TABS);
  /** It reads the whole log of the server, so not before somebody asks. */
  const [securityOpened, setSecurityOpened] = useState(false);

  useEffect(() => {
    if (tab === "security") setSecurityOpened(true);
  }, [tab]);

  useEffect(() => {
    async function load() {
      try {
        const [serverData, projectsData] = await Promise.all([
          serverService.getServer(id),
          projectService.listServerProjects(id),
        ]);
        setServer(serverData);
        setProjects(projectsData);
      } catch (e) {
        console.error("Failed to load server:", e);
      } finally {
        setLoading(false);
      }
    }
    load();
  }, [id]);

  function toggleMonitored() {
    if (!server) return;
    const monitored = !server.monitored;
    serverService
      .setServerMonitored(id, monitored)
      .then(() => setServer({ ...server, monitored }))
      .catch((e) => console.error("Failed to change the background check:", e));
  }

  function handleProjectAdded(project: Project) {
    setProjects((prev) => [...prev, project]);
    setShowAddForm(false);
  }

  function handleProjectDeleted(projectId: string) {
    setProjects((prev) => prev.filter((p) => p.id !== projectId));
  }

  function handleProjectImported(project: Project) {
    setProjects((prev) => [...prev, project]);
  }

  if (loading) {
    return (
      <Card className="p-12 text-center">
        <Spinner size="lg" />
        <p className="mt-4 text-muted">Loading...</p>
      </Card>
    );
  }

  if (!server) {
    return (
      <Card className="p-12 text-center">
        <p className="text-muted">Server not found</p>
        <Button onClick={() => navigate("/servers")} className="mt-4">
          Back to Servers
        </Button>
      </Card>
    );
  }

  return (
    <div>
      <PageHeader
        title={server.name}
        note={`${server.username}@${server.host}:${server.port}, signs in with a ${server.auth_type}, added ${new Date(server.created_at).toLocaleDateString()}`}
      >
        <Button
          variant="secondary"
          aria-pressed={server.monitored}
          title="Checks this server every minute, also with the window closed, and notifies you when it does not answer, its disk is almost full or a container is down"
          onClick={toggleMonitored}
        >
          Watch: {server.monitored ? "on" : "off"}
        </Button>
        <RestartServerButton serverId={id} serverName={server.name} />
        <Button variant="secondary" onClick={() => navigate(`/servers/${id}/edit`)}>
          Edit
        </Button>
      </PageHeader>

      {server.monitored && health && (
        <div className="mb-6">
          <ServerHealthInfo health={health} />
        </div>
      )}

      <Tabs tabs={TABS} value={tab} onChange={setTab} />

      {/* Hidden, not removed: what was typed or loaded in one view stays while another is open. */}
      <div className="mt-6" hidden={tab !== "projects"}>
        <div className="mb-4">
          <div className="flex flex-wrap gap-2">
            <Button variant="secondary" size="sm" onClick={() => setShowDiscover(true)}>
              <span className="flex items-center gap-1.5">
                <svg className="w-4 h-4" fill="none" stroke="currentColor" viewBox="0 0 24 24">
                  <path strokeLinecap="round" strokeLinejoin="round" strokeWidth={2} d="M21 21l-6-6m2-5a7 7 0 11-14 0 7 7 0 0114 0z" />
                </svg>
                Discover
              </span>
            </Button>
            <Button size="sm" onClick={() => setShowAddForm(true)}>
              Add project
            </Button>
          </div>
        </div>

        {showAddForm && (
          <Card className="p-5 mb-4">
            <AddProjectForm
              serverId={id}
              onProjectAdded={handleProjectAdded}
              onCancel={() => setShowAddForm(false)}
            />
          </Card>
        )}

        {projects.length === 0 && !showAddForm ? (
          <Card className="p-8 text-center">
            <p className="text-muted mb-4">No projects yet</p>
            <div className="flex gap-3 justify-center">
              <Button variant="secondary" onClick={() => setShowDiscover(true)}>
                <span className="flex items-center gap-1.5">
                  <svg className="w-4 h-4" fill="none" stroke="currentColor" viewBox="0 0 24 24">
                    <path strokeLinecap="round" strokeLinejoin="round" strokeWidth={2} d="M21 21l-6-6m2-5a7 7 0 11-14 0 7 7 0 0114 0z" />
                  </svg>
                  Discover Existing
                </span>
              </Button>
              <Button onClick={() => setShowAddForm(true)}>
                Add project
              </Button>
            </div>
          </Card>
        ) : (
          <ProjectList
            projects={projects}
            onDelete={handleProjectDeleted}
            onDeploy={() => {}}
            onAdded={(project) => {
              if (project.server_id === id) handleProjectAdded(project);
            }}
          />
        )}
      </div>

      <DiscoverProjectsModal
        open={showDiscover}
        serverId={id}
        onImport={handleProjectImported}
        onClose={() => setShowDiscover(false)}
      />

      <div className="mt-6" hidden={tab !== "containers"}>
        <ContainersPanel serverId={id} />
      </div>

      <div className="mt-6" hidden={tab !== "logs"}>
        <LogSearchPanel search={(text, minutes) => monitoringService.searchLogs(id, text, minutes)} />
      </div>

      {securityOpened && (
        <div className="mt-6" hidden={tab !== "security"}>
          <SecurityPanel serverId={id} serverName={server.name} username={server.username} />
        </div>
      )}

      {tab === "vpn" && (
        <div className="mt-6">
          <VpnPanel serverId={id} serverName={server.name} projects={projects.length} />
        </div>
      )}

      {/* Only while it is open: a chart cannot measure itself in a hidden view. */}
      {tab === "usage" && (
        <div className="mt-6">
          <ServerHistory serverId={id} monitored={server.monitored} />
        </div>
      )}

      <div className="mt-6" hidden={tab !== "files"}>
        <FilesPanel key={id} serverId={id} />
      </div>

      <div className="mt-6" hidden={tab !== "cron"}>
        <CronJobsPanel serverId={id} />
      </div>

      <div className="mt-6" hidden={tab !== "commands"}>
        <SavedCommandsPanel serverId={id} serverName={server.name} />
      </div>

      {/* Never inside a hidden view: xterm cannot measure itself there. */}
      <h3 className="text-lg font-semibold text-ink mt-10 mb-4">Terminal</h3>
      <TerminalTabs serverId={id} />
    </div>
  );
}
