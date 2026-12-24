import { useEffect, useState } from "react";
import { useParams, useNavigate } from "react-router-dom";
import { invoke } from "@tauri-apps/api/core";
import type { Server, Project } from "@/types";
import {
  Button,
  Card,
  Spinner,
  TerminalTabs,
  ProjectList,
  AddProjectForm,
  DiscoverProjectsModal,
  CronJobsPanel,
} from "@/components";
import { FilesPanel } from "@/components/FilesPanel";
import { ContainersPanel } from "@/components/infra/ContainersPanel";

export function ServerDetailPage() {
  const { id } = useParams<{ id: string }>();
  const navigate = useNavigate();
  const [server, setServer] = useState<Server | null>(null);
  const [loading, setLoading] = useState(true);
  const [projects, setProjects] = useState<Project[]>([]);
  const [showAddForm, setShowAddForm] = useState(false);
  const [showDiscover, setShowDiscover] = useState(false);

  useEffect(() => {
    async function load() {
      if (!id) return;
      try {
        const [serverData, projectsData] = await Promise.all([
          invoke<Server | null>("get_server", { id }),
          invoke<Project[]>("list_server_projects", { serverId: id }),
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
        <p className="mt-4 text-gray-600 dark:text-gray-300">Loading...</p>
      </Card>
    );
  }

  if (!server) {
    return (
      <Card className="p-12 text-center">
        <p className="text-gray-600 dark:text-gray-300">Server not found</p>
        <Button onClick={() => navigate("/servers")} className="mt-4">
          Back to Servers
        </Button>
      </Card>
    );
  }

  return (
    <div>
      <Button variant="secondary" onClick={() => navigate("/servers")} className="mb-6">
        ← Back
      </Button>

      <Card className="p-6">
        <div className="flex items-center gap-4 mb-6">
          <div className="w-14 h-14 rounded-xl bg-gradient-to-br from-emerald-400 to-cyan-500 flex items-center justify-center shadow-lg">
            <svg className="w-7 h-7 text-white" fill="none" stroke="currentColor" viewBox="0 0 24 24">
              <path strokeLinecap="round" strokeLinejoin="round" strokeWidth={2} d="M5 12h14M5 12a2 2 0 01-2-2V6a2 2 0 012-2h14a2 2 0 012 2v4a2 2 0 01-2 2M5 12a2 2 0 00-2 2v4a2 2 0 002 2h14a2 2 0 002-2v-4a2 2 0 00-2-2" />
            </svg>
          </div>
          <div>
            <h2 className="text-2xl font-bold text-gray-800 dark:text-white">{server.name}</h2>
            <p className="text-gray-500 dark:text-gray-400 font-mono">
              {server.username}@{server.host}:{server.port}
            </p>
          </div>
        </div>

        <div className="grid grid-cols-2 gap-4 text-sm">
          <div>
            <span className="text-gray-500 dark:text-gray-400">Auth Type</span>
            <p className="text-gray-800 dark:text-white font-medium capitalize">{server.auth_type}</p>
          </div>
          <div>
            <span className="text-gray-500 dark:text-gray-400">Created</span>
            <p className="text-gray-800 dark:text-white font-medium">
              {new Date(server.created_at).toLocaleDateString()}
            </p>
          </div>
        </div>
      </Card>

      <div className="flex items-center justify-between mt-8 mb-4">
        <h3 className="text-lg font-semibold text-gray-800 dark:text-white">Projects</h3>
        <div className="flex gap-2">
          <Button variant="secondary" size="sm" onClick={() => setShowDiscover(true)}>
            <span className="flex items-center gap-1.5">
              <svg className="w-4 h-4" fill="none" stroke="currentColor" viewBox="0 0 24 24">
                <path strokeLinecap="round" strokeLinejoin="round" strokeWidth={2} d="M21 21l-6-6m2-5a7 7 0 11-14 0 7 7 0 0114 0z" />
              </svg>
              Discover
            </span>
          </Button>
          <Button size="sm" onClick={() => setShowAddForm(true)}>
            + Add Project
          </Button>
        </div>
      </div>

      {showAddForm && (
        <Card className="p-5 mb-4">
          <AddProjectForm
            serverId={id!}
            onProjectAdded={handleProjectAdded}
            onCancel={() => setShowAddForm(false)}
          />
        </Card>
      )}

      {projects.length === 0 && !showAddForm ? (
        <Card className="p-8 text-center">
          <p className="text-gray-500 dark:text-gray-400 mb-4">No projects yet</p>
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
              + Add Project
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

      <DiscoverProjectsModal
        open={showDiscover}
        serverId={id!}
        onImport={handleProjectImported}
        onClose={() => setShowDiscover(false)}
      />

      <div className="mt-8">
        <ContainersPanel serverId={id!} />
      </div>

      <div className="mt-8">
        <FilesPanel key={id} serverId={id!} />
      </div>

      <div className="mt-8 mb-4">
        <CronJobsPanel serverId={id!} />
      </div>

      <h3 className="text-lg font-semibold text-gray-800 dark:text-white mt-8 mb-4">Terminal</h3>
      <TerminalTabs serverId={id!} />
    </div>
  );
}
