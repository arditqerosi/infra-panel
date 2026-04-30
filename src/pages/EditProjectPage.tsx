import { useEffect, useState } from "react";
import { useParams, useNavigate } from "react-router-dom";
import { invoke } from "@tauri-apps/api/core";
import type { Project } from "@/types";
import { Button, Card, Spinner } from "@/components";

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
    <div>
      <Button variant="secondary" onClick={() => navigate(`/servers/${id}`)} className="mb-6">
        ← Back
      </Button>

      <Card className="p-8">
        <h2 className="text-xl font-semibold text-gray-900 dark:text-white mb-6">
          Edit Project
        </h2>

        <form onSubmit={handleSubmit} className="space-y-5">
          <div>
            <label className="block text-sm font-medium text-gray-900 dark:text-gray-300 mb-2">
              Project Name
            </label>
            <input
              type="text"
              value={form.name}
              onChange={(e) => setForm({ ...form, name: e.target.value })}
              required
              className="w-full px-4 py-3 rounded-xl glass-input text-gray-800 dark:text-white"
            />
          </div>

          <div>
            <label className="block text-sm font-medium text-gray-900 dark:text-gray-300 mb-2">
              Deploy Path
            </label>
            <input
              type="text"
              value={form.deploy_path}
              onChange={(e) => setForm({ ...form, deploy_path: e.target.value })}
              required
              className="w-full px-4 py-3 rounded-xl glass-input text-gray-800 dark:text-white font-mono"
            />
          </div>

          <div>
            <label className="block text-sm font-medium text-gray-900 dark:text-gray-300 mb-2">
              GitHub Repo URL <span className="text-gray-400">(optional)</span>
            </label>
            <input
              type="text"
              value={form.repo_url}
              onChange={(e) => setForm({ ...form, repo_url: e.target.value })}
              placeholder="https://github.com/user/repo.git"
              className="w-full px-4 py-3 rounded-xl glass-input text-gray-800 dark:text-white font-mono"
            />
          </div>

          {form.repo_url && (
            <div>
              <label className="block text-sm font-medium text-gray-900 dark:text-gray-300 mb-2">
                Branch
              </label>
              <input
                type="text"
                value={form.branch}
                onChange={(e) => setForm({ ...form, branch: e.target.value })}
                className="w-full px-4 py-3 rounded-xl glass-input text-gray-800 dark:text-white font-mono"
              />
            </div>
          )}

          <div>
            <label className="block text-sm font-medium text-gray-900 dark:text-gray-300 mb-2">
              Compose File
            </label>
            <input
              type="text"
              value={form.compose_file}
              onChange={(e) => setForm({ ...form, compose_file: e.target.value })}
              className="w-full px-4 py-3 rounded-xl glass-input text-gray-800 dark:text-white font-mono"
            />
          </div>

          <div>
            <label className="block text-sm font-medium text-gray-900 dark:text-gray-300 mb-2">
              Pre-deploy Command <span className="text-gray-400">(optional)</span>
            </label>
            <input
              type="text"
              value={form.pre_deploy}
              onChange={(e) => setForm({ ...form, pre_deploy: e.target.value })}
              placeholder="npm run build"
              className="w-full px-4 py-3 rounded-xl glass-input text-gray-800 dark:text-white font-mono"
            />
          </div>

          <div>
            <label className="block text-sm font-medium text-gray-900 dark:text-gray-300 mb-2">
              Post-deploy Command <span className="text-gray-400">(optional)</span>
            </label>
            <input
              type="text"
              value={form.post_deploy}
              onChange={(e) => setForm({ ...form, post_deploy: e.target.value })}
              placeholder="docker system prune -f"
              className="w-full px-4 py-3 rounded-xl glass-input text-gray-800 dark:text-white font-mono"
            />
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
    </div>
  );
}
