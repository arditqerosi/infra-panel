import { useEffect, useState } from "react";
import { useParams, useNavigate } from "react-router-dom";
import { useService } from "@/di";
import { ProjectService } from "@/services/project.service";
import { ServerService } from "@/services/server.service";
import type { BackupSchedule, DeployedBy, Server } from "@/types";
import { PageHeader, Button, Card, Select, Spinner, TextField } from "@/components";
import { ProjectEnvPanel } from "@/components/ProjectEnvPanel";

export function EditProjectPage() {
  const projectService = useService(ProjectService);
  const serverService = useService(ServerService);
  const { id, projectId } = useParams<{ id: string; projectId: string }>();
  const navigate = useNavigate();
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [form, setForm] = useState({
    name: "",
    repo_url: "",
    branch: "main",
    deploy_path: "",
    compose_file: "docker-compose.yml",
    pre_deploy: "",
    post_deploy: "",
    environment: "",
    auto_deploy: false,
    backup_before_deploy: false,
    backup_schedule: "" as BackupSchedule | "",
    backup_hour: 3,
    backup_copy_to: "",
    deployed_by: "app" as DeployedBy,
    only_when_ci_passed: false,
  });
  const [servers, setServers] = useState<Server[]>([]);
  const byCi = form.deployed_by === "ci" && !!form.repo_url;

  useEffect(() => {
    serverService.listServers().then(setServers).catch(() => {});
  }, []);

  useEffect(() => {
    async function load() {
      if (!projectId) return;
      try {
        const project = await projectService.getProject(projectId);
        if (project) {
          setForm({
            name: project.name,
            repo_url: project.repo_url ?? "",
            branch: project.branch,
            deploy_path: project.deploy_path,
            compose_file: project.compose_file,
            pre_deploy: project.pre_deploy ?? "",
            post_deploy: project.post_deploy ?? "",
            environment: project.environment ?? "",
            auto_deploy: project.auto_deploy,
            backup_before_deploy: project.backup_before_deploy,
            backup_schedule: project.backup_schedule ?? "",
            backup_hour: project.backup_hour,
            backup_copy_to: project.backup_copy_to ?? "",
            deployed_by: project.deployed_by,
            only_when_ci_passed: project.only_when_ci_passed,
          });
        }
      } catch (e) {
        console.error("Failed to load project:", e);
      } finally {
        setLoading(false);
      }
    }
    load();
  }, [projectId]);

  async function handleSubmit(e: React.FormEvent) {
    e.preventDefault();
    setSaving(true);
    setError(null);
    try {
      await projectService.updateProject({
          id: projectId!,
          name: form.name,
          repo_url: form.repo_url || null,
          branch: form.branch || null,
          deploy_path: form.deploy_path,
          compose_file: form.compose_file || null,
          pre_deploy: form.pre_deploy || null,
          post_deploy: form.post_deploy || null,
          environment: form.environment.trim() || null,
          auto_deploy: form.auto_deploy && !!form.repo_url && !byCi,
          backup_before_deploy: form.backup_before_deploy,
          backup_schedule: form.backup_schedule || null,
          backup_hour: form.backup_hour,
          backup_copy_to: form.backup_copy_to || null,
          deployed_by: byCi ? "ci" : "app",
          only_when_ci_passed: form.only_when_ci_passed && !!form.repo_url && !byCi,
        });
      navigate(`/servers/${id}`);
    } catch (e) {
      setError(String(e));
    } finally {
      setSaving(false);
    }
  }

  if (loading) {
    return (
      <Card className="p-12 text-center">
        <Spinner size="lg" />
      </Card>
    );
  }

  return (
    <div className="max-w-2xl">
      <Button variant="secondary" onClick={() => navigate(`/servers/${id}`)} className="mb-6">
        Back
      </Button>

      <PageHeader title="Edit project" />
      <Card flat>

        <form onSubmit={handleSubmit} className="space-y-5">
          <div>
            <label className="block text-sm font-medium text-ink mb-2">
              Project Name
            </label>
            <TextField
              value={form.name}
              onChange={(value) => setForm({ ...form, name: value })}
              required
            />
          </div>

          <div>
            <label className="block text-sm font-medium text-ink mb-2">
              Deploy Path
            </label>
            <TextField
              mono
              value={form.deploy_path}
              onChange={(value) => setForm({ ...form, deploy_path: value })}
              required
            />
          </div>

          <div>
            <label className="block text-sm font-medium text-ink mb-2">
              Repository URL <span className="text-muted">(optional)</span>
            </label>
            <TextField
              mono
              value={form.repo_url}
              onChange={(value) => setForm({ ...form, repo_url: value })}
              placeholder="https://github.com/user/repo.git"
            />
          </div>

          {form.repo_url && (
            <div>
              <label className="block text-sm font-medium text-ink mb-2">
                Branch
              </label>
              <TextField
                mono
                value={form.branch}
                onChange={(value) => setForm({ ...form, branch: value })}
              />
            </div>
          )}

          <div>
            <label className="block text-sm font-medium text-ink mb-2">
              Compose File
            </label>
            <TextField
              mono
              value={form.compose_file}
              onChange={(value) => setForm({ ...form, compose_file: value })}
            />
          </div>

          <div>
            <label className="block text-sm font-medium text-ink mb-2">
              Pre-deploy Command <span className="text-muted">(optional)</span>
            </label>
            <TextField
              mono
              value={form.pre_deploy}
              onChange={(value) => setForm({ ...form, pre_deploy: value })}
              placeholder="npm run build"
            />
          </div>

          <div>
            <label className="block text-sm font-medium text-ink mb-2">
              Post-deploy Command <span className="text-muted">(optional)</span>
            </label>
            <TextField
              mono
              value={form.post_deploy}
              onChange={(value) => setForm({ ...form, post_deploy: value })}
              placeholder="docker system prune -f"
            />
          </div>

          <div>
            <label className="block text-sm font-medium text-ink mb-2">
              Environment <span className="text-muted">(optional)</span>
            </label>
            <TextField
              value={form.environment}
              onChange={(value) => setForm({ ...form, environment: value })}
              placeholder="production"
            />
          </div>

          {form.repo_url && (
            <Select
              label="Deployed by"
              value={form.deployed_by}
              onChange={(value) => setForm({ ...form, deployed_by: value as DeployedBy })}
              options={[
                { value: "app", label: "This app" },
                { value: "ci", label: "CI of the repository" },
              ]}
              hint={
                byCi
                  ? "Deploy then starts or repeats a CI run, and this app never deploys over it. You get a notification when a run on the branch fails. It needs a git account for the repository's host."
                  : "Choose CI when a workflow or pipeline of the repository deploys this project already."
              }
            />
          )}

          {form.repo_url && !byCi && (
            <div className="flex items-center gap-4">
              <Button
                variant="secondary"
                active={form.only_when_ci_passed}
                aria-pressed={form.only_when_ci_passed}
                onClick={() => setForm({ ...form, only_when_ci_passed: !form.only_when_ci_passed })}
              >
                Only when CI passed: {form.only_when_ci_passed ? "on" : "off"}
              </Button>
              <p className="text-sm text-muted">
                Deploys only a commit whose CI passed. Auto-deploy waits while CI runs. By hand you can still deploy after
                a warning, and a rollback is not checked. You get a notification when a run on the branch fails. It needs
                a git account for the repository's host.
              </p>
            </div>
          )}

          {form.repo_url && !byCi && (
            <div className="flex items-center gap-4">
              <Button
                variant="secondary"
                active={form.auto_deploy}
                aria-pressed={form.auto_deploy}
                onClick={() => setForm({ ...form, auto_deploy: !form.auto_deploy })}
              >
                Auto-deploy: {form.auto_deploy ? "on" : "off"}
              </Button>
              <p className="text-sm text-muted">
                Deploys a new commit on {form.branch} within about a minute, while this app runs. A closed window is fine.
              </p>
            </div>
          )}

          <div className="flex items-center gap-4">
            <Button
              variant="secondary"
              active={form.backup_before_deploy}
              aria-pressed={form.backup_before_deploy}
              onClick={() => setForm({ ...form, backup_before_deploy: !form.backup_before_deploy })}
            >
              Backup: {form.backup_before_deploy ? "on" : "off"}
            </Button>
            <p className="text-sm text-muted">
              Backs up the project's databases before each deploy. If that fails, nothing is deployed. The last 10 are kept.
            </p>
          </div>

          <div className="grid gap-4 sm:grid-cols-3">
            <Select
              label="Scheduled backup"
              value={form.backup_schedule}
              onChange={(value) => setForm({ ...form, backup_schedule: value as BackupSchedule | "" })}
              options={[
                { value: "", label: "Off" },
                { value: "daily", label: "Every day" },
                { value: "weekly", label: "Every Monday" },
              ]}
            />
            {form.backup_schedule && (
              <Select
                label="At"
                value={String(form.backup_hour)}
                onChange={(value) => setForm({ ...form, backup_hour: Number(value) })}
                options={Array.from({ length: 24 }, (_, hour) => ({ value: String(hour), label: `${String(hour).padStart(2, "0")}:00` }))}
              />
            )}
            <Select
              label="Copy backups to"
              value={form.backup_copy_to}
              onChange={(backup_copy_to) => setForm({ ...form, backup_copy_to })}
              options={[
                { value: "", label: "Nowhere" },
                { value: "local", label: "This computer" },
                ...servers.filter((server) => server.id !== id).map((server) => ({ value: server.id, label: server.name })),
              ]}
            />
          </div>
          <p className="text-sm text-muted">
            Scheduled backups are made while this app runs. A time that passed while the computer slept is made up for
            when it wakes. The server keeps the last 10 scheduled backups, the copies the last 30. Scheduled backups
            and those made by hand are copied, so a lost server does not take them with it.
          </p>

          {error && (
            <div className="p-4 rounded-xl status-error">
              <span className="text-sm">{error}</span>
            </div>
          )}

          <div className="flex gap-3 pt-4">
            <Button type="submit" loading={saving} className="flex-1 px-6 py-3">
              {saving ? "Saving..." : "Save Changes"}
            </Button>
            <Button type="button" variant="secondary" onClick={() => navigate(`/servers/${id}`)} className="px-6 py-3">
              Cancel
            </Button>
          </div>
        </form>
      </Card>

      <Card flat className="mt-10 border-t border-line pt-8">
        <ProjectEnvPanel projectId={projectId!} />
      </Card>
    </div>
  );
}
