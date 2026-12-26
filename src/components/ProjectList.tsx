import { useCallback, useEffect, useState } from "react";
import { useNavigate } from "react-router-dom";
import { invoke } from "@tauri-apps/api/core";
import { api } from "@/api";
import { formatTime } from "@/lib/format";
import type { Project, Deployment, GitCommit } from "@/types";
import { Button, Card, ConfirmModal, DeployLogModal } from "@/components";
import { AddEnvironmentModal } from "@/components/AddEnvironmentModal";
import { BackupsModal } from "@/components/BackupsModal";
import { DeployPreviewModal } from "@/components/DeployPreviewModal";
import { DeployHistoryModal } from "@/components/DeployHistoryModal";
import { EnvironmentTag, Notice } from "@/components/infra/bits";

interface Props {
  projects: Project[];
  onDelete: (id: string) => void;
  onDeploy: (id: string) => void;
  /** A new environment of a project, maybe on another server. */
  onAdded: (project: Project) => void;
}

export function ProjectList({ projects, onDelete, onDeploy, onAdded }: Props) {
  const navigate = useNavigate();
  const [deleteId, setDeleteId] = useState<string | null>(null);
  const [deploying, setDeploying] = useState<string | null>(null);
  const [copying, setCopying] = useState<Project | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [latest, setLatest] = useState<Record<string, GitCommit>>({});
  const [backups, setBackups] = useState<Project | null>(null);
  const [history, setHistory] = useState<Project | null>(null);
  const [preview, setPreview] = useState<Project | null>(null);
  /** When a deploy is planned, by project. */
  const [planned, setPlanned] = useState<Record<string, string>>({});
  const [activeDeploymentId, setActiveDeploymentId] = useState<string | null>(null);

  // Only an extra on the card: without a matching git account there is nothing to show.
  const withRepo = projects.filter((p) => p.repo_url).map((p) => p.id).join(",");
  useEffect(() => {
    for (const id of withRepo.split(",").filter(Boolean)) {
      api
        .latestCommit(id)
        .then((commit) => commit && setLatest((old) => ({ ...old, [id]: commit })))
        .catch(() => {});
    }
  }, [withRepo]);

  const loadPlanned = useCallback(() => {
    api
      .listPlannedDeploys()
      .then((list) => setPlanned(Object.fromEntries(list.map((plan) => [plan.project_id, plan.at]))))
      .catch(() => {});
  }, []);
  useEffect(() => {
    loadPlanned();
    // A plan is gone once it ran.
    const timer = setInterval(loadPlanned, 30_000);
    return () => clearInterval(timer);
  }, [loadPlanned]);

  async function handleDelete() {
    if (!deleteId) return;
    try {
      await invoke("delete_project", { id: deleteId });
      onDelete(deleteId);
    } catch (e) {
      console.error("Failed to delete project:", e);
    }
    setDeleteId(null);
  }

  async function handleDeploy(id: string) {
    setDeploying(id);
    setError(null);
    try {
      const deployment = await invoke<Deployment>("trigger_deploy", { projectId: id });
      setActiveDeploymentId(deployment.id);
      onDeploy(id);
    } catch (e) {
      setError(String(e));
    }
    setDeploying(null);
  }

  if (projects.length === 0) return null;

  return (
    <>
      {error && <Notice kind="error">{error}</Notice>}
      <div className="space-y-3">
        {projects.map((project) => (
          <Card key={project.id} className="p-4">
            <div className="flex flex-wrap items-center justify-between gap-4">
              <div className="flex min-w-0 items-center gap-3">
                <div className="w-10 h-10 shrink-0 rounded-2xl bg-server/15 flex items-center justify-center">
                  <svg className="w-5 h-5 text-server" fill="none" stroke="currentColor" viewBox="0 0 24 24">
                    <path strokeLinecap="round" strokeLinejoin="round" strokeWidth={2} d="M3 7v10a2 2 0 002 2h14a2 2 0 002-2V9a2 2 0 00-2-2h-6l-2-2H5a2 2 0 00-2 2z" />
                  </svg>
                </div>
                <div className="min-w-0">
                  <div className="flex flex-wrap items-center gap-2">
                    <h4 className="font-semibold text-ink">{project.name}</h4>
                    {project.environment && (
                      <EnvironmentTag environment={project.environment} />
                    )}
                    {project.auto_deploy && (
                      <span className="text-xs px-2 py-0.5 rounded-full bg-busybg text-busyink">
                        auto-deploy
                      </span>
                    )}
                    {planned[project.id] && (
                      <span className="text-xs px-2 py-0.5 rounded-full bg-busybg text-busyink">
                        deploys {formatTime(planned[project.id])}
                      </span>
                    )}
                    {project.discovered && (
                      <span className="text-xs px-2 py-0.5 rounded-full bg-warnbg text-warnink">
                        discovered
                      </span>
                    )}
                  </div>
                  <p className="text-sm text-muted font-mono break-all">{project.deploy_path}</p>
                  <div className="flex flex-wrap items-center gap-x-3 gap-y-1 mt-1 text-xs text-muted">
                    {project.repo_url && (
                      <span className="flex items-center gap-1">
                        <svg className="w-3 h-3" fill="currentColor" viewBox="0 0 16 16">
                          <path d="M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27.68 0 1.36.09 2 .27 1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.013 8.013 0 0016 8c0-4.42-3.58-8-8-8z" />
                        </svg>
                        {project.branch}
                      </span>
                    )}
                    <span>{project.compose_file}</span>
                    {latest[project.id] && (
                      <span className="truncate max-w-xs" title={`${latest[project.id].author}, ${latest[project.id].at}`}>
                        {latest[project.id].hash.slice(0, 7)} {latest[project.id].subject}
                      </span>
                    )}
                  </div>
                </div>
              </div>
              <div className="flex flex-wrap items-center gap-2">
                <Button
                  variant="primary"
                  size="sm"
                  onClick={() => handleDeploy(project.id)}
                  loading={deploying === project.id}
                >
                  Deploy
                </Button>
                <Button variant="secondary" size="sm" title="What the next deploy brings, or deploy at a chosen time" onClick={() => setPreview(project)}>
                  Preview
                </Button>
                <Button variant="secondary" size="sm" onClick={() => setHistory(project)}>
                  History
                </Button>
                <Button variant="secondary" size="sm" onClick={() => setBackups(project)}>
                  Backups
                </Button>
                <Button variant="secondary" size="sm" title="The same app on another server, folder or branch" onClick={() => setCopying(project)}>
                  + Environment
                </Button>
                <Button
                  variant="secondary"
                  size="sm"
                  onClick={() => navigate(`/servers/${project.server_id}/projects/${project.id}/edit`)}
                >
                  Edit
                </Button>
                <Button
                  variant="danger"
                  size="sm"
                  onClick={() => setDeleteId(project.id)}
                >
                  Delete
                </Button>
              </div>
            </div>
          </Card>
        ))}
      </div>

      <ConfirmModal
        open={!!deleteId}
        title="Delete Project"
        message="This will remove the project and all its deployment history. Files on the server will not be affected."
        confirmText="Delete"
        onConfirm={handleDelete}
        onCancel={() => setDeleteId(null)}
        danger
      />

      {preview && (
        <DeployPreviewModal
          project={preview}
          plannedAt={planned[preview.id]}
          onClose={() => setPreview(null)}
          onDeploy={() => {
            setPreview(null);
            handleDeploy(preview.id);
          }}
          onPlanned={loadPlanned}
        />
      )}

      {history && (
        <DeployHistoryModal
          project={history}
          onClose={() => setHistory(null)}
          onStarted={(deployment) => {
            setHistory(null);
            setActiveDeploymentId(deployment.id);
          }}
        />
      )}

      {backups && <BackupsModal project={backups} onClose={() => setBackups(null)} />}

      {copying && (
        <AddEnvironmentModal
          project={copying}
          onClose={() => setCopying(null)}
          onAdded={(project) => {
            setCopying(null);
            onAdded(project);
          }}
        />
      )}

      {activeDeploymentId && (
        <DeployLogModal
          deploymentId={activeDeploymentId}
          onClose={() => setActiveDeploymentId(null)}
        />
      )}
    </>
  );
}
