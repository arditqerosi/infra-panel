import { useEffect, useState } from "react";
import { useParams, useNavigate } from "react-router-dom";
import { invoke } from "@tauri-apps/api/core";
import type { Project } from "@/types";
import { PageHeader, Button, Card, Spinner, TextField } from "@/components";
import { ProjectEnvPanel } from "@/components/ProjectEnvPanel";

export function EditProjectPage() {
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
  });

  useEffect(() => {
    async function load() {
      if (!projectId) return;
      try {
        const project = await invoke<Project | null>("get_project", { id: projectId });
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
      await invoke("update_project", {
        data: {
          id: projectId,
          name: form.name,
          repo_url: form.repo_url || null,
          branch: form.branch || null,
          deploy_path: form.deploy_path,
          compose_file: form.compose_file || null,
          pre_deploy: form.pre_deploy || null,
          post_deploy: form.post_deploy || null,
          environment: form.environment.trim() || null,
          auto_deploy: form.auto_deploy && !!form.repo_url,
          backup_before_deploy: form.backup_before_deploy,
        },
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
