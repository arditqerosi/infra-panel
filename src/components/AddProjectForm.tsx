import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { CreateProject, Project } from "@/types";
import { Button } from "@/components/Button";

interface Props {
  serverId: string;
  onProjectAdded: (project: Project) => void;
  onCancel: () => void;
  initialData?: Partial<CreateProject> & { discovered?: boolean };
}

export function AddProjectForm({ serverId, onProjectAdded, onCancel, initialData }: Props) {
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [form, setForm] = useState<CreateProject>({
    server_id: serverId,
    name: initialData?.name ?? "",
    repo_url: initialData?.repo_url ?? "",
    branch: initialData?.branch ?? "main",
    deploy_path: initialData?.deploy_path ?? "",
    compose_file: initialData?.compose_file ?? "docker-compose.yml",
    pre_deploy: initialData?.pre_deploy ?? "",
    post_deploy: initialData?.post_deploy ?? "",
  });

  async function handleSubmit(e: React.FormEvent) {
    e.preventDefault();
    setLoading(true);
    setError(null);

    try {
      const data: CreateProject = {
        ...form,
        repo_url: form.repo_url || undefined,
        pre_deploy: form.pre_deploy || undefined,
        post_deploy: form.post_deploy || undefined,
      };
      const project = await invoke<Project>("create_project", {
        data,
        discovered: initialData?.discovered ?? false,
      });
      onProjectAdded(project);
    } catch (e) {
      setError(String(e));
    } finally {
      setLoading(false);
    }
  }

  return (
    <form onSubmit={handleSubmit} className="space-y-4">
      <div>
        <label className="block text-sm font-medium text-gray-700 dark:text-gray-300 mb-1">
          Project Name
        </label>
        <input
          type="text"
          value={form.name}
          onChange={(e) => setForm({ ...form, name: e.target.value })}
          placeholder="my-app"
          required
          className="w-full px-4 py-2.5 rounded-xl glass-input text-gray-800 dark:text-white placeholder-gray-400"
        />
      </div>

      <div>
        <label className="block text-sm font-medium text-gray-700 dark:text-gray-300 mb-1">
          Deploy Path
        </label>
        <input
          type="text"
          value={form.deploy_path}
          onChange={(e) => setForm({ ...form, deploy_path: e.target.value })}
          placeholder="/opt/my-app"
          required
          className="w-full px-4 py-2.5 rounded-xl glass-input text-gray-800 dark:text-white placeholder-gray-400 font-mono"
        />
      </div>

      <div>
        <label className="block text-sm font-medium text-gray-700 dark:text-gray-300 mb-1">
          GitHub Repo URL <span className="text-gray-400">(optional)</span>
        </label>
        <input
          type="text"
          value={form.repo_url}
          onChange={(e) => setForm({ ...form, repo_url: e.target.value })}
          placeholder="https://github.com/user/repo.git"
          className="w-full px-4 py-2.5 rounded-xl glass-input text-gray-800 dark:text-white placeholder-gray-400 font-mono"
        />
      </div>

      {form.repo_url && (
        <div>
          <label className="block text-sm font-medium text-gray-700 dark:text-gray-300 mb-1">
            Branch
          </label>
          <input
            type="text"
            value={form.branch}
            onChange={(e) => setForm({ ...form, branch: e.target.value })}
            placeholder="main"
            className="w-full px-4 py-2.5 rounded-xl glass-input text-gray-800 dark:text-white placeholder-gray-400 font-mono"
          />
        </div>
      )}

      <div>
        <label className="block text-sm font-medium text-gray-700 dark:text-gray-300 mb-1">
          Compose File
        </label>
        <input
          type="text"
          value={form.compose_file}
          onChange={(e) => setForm({ ...form, compose_file: e.target.value })}
          placeholder="docker-compose.yml"
          className="w-full px-4 py-2.5 rounded-xl glass-input text-gray-800 dark:text-white placeholder-gray-400 font-mono"
        />
      </div>

      <div>
        <label className="block text-sm font-medium text-gray-700 dark:text-gray-300 mb-1">
          Pre-deploy Command <span className="text-gray-400">(optional)</span>
        </label>
        <input
          type="text"
          value={form.pre_deploy}
          onChange={(e) => setForm({ ...form, pre_deploy: e.target.value })}
          placeholder="npm run build"
          className="w-full px-4 py-2.5 rounded-xl glass-input text-gray-800 dark:text-white placeholder-gray-400 font-mono"
        />
      </div>

      <div>
        <label className="block text-sm font-medium text-gray-700 dark:text-gray-300 mb-1">
          Post-deploy Command <span className="text-gray-400">(optional)</span>
        </label>
        <input
          type="text"
          value={form.post_deploy}
          onChange={(e) => setForm({ ...form, post_deploy: e.target.value })}
          placeholder="docker system prune -f"
          className="w-full px-4 py-2.5 rounded-xl glass-input text-gray-800 dark:text-white placeholder-gray-400 font-mono"
        />
      </div>

      {error && (
        <div className="p-3 rounded-xl status-error">
          <div className="flex items-center gap-2">
            <svg className="w-5 h-5 flex-shrink-0" fill="currentColor" viewBox="0 0 20 20">
              <path fillRule="evenodd" d="M10 18a8 8 0 100-16 8 8 0 000 16zM8.707 7.293a1 1 0 00-1.414 1.414L8.586 10l-1.293 1.293a1 1 0 101.414 1.414L10 11.414l1.293 1.293a1 1 0 001.414-1.414L11.414 10l1.293-1.293a1 1 0 00-1.414-1.414L10 8.586 8.707 7.293z" clipRule="evenodd" />
            </svg>
            <span className="text-sm">{error}</span>
          </div>
        </div>
      )}

      <div className="flex gap-3 pt-2">
        <Button type="submit" loading={loading} className="flex-1 px-6 py-2.5">
          {loading ? "Adding..." : "Add Project"}
        </Button>
        <Button type="button" variant="secondary" onClick={onCancel} className="px-6 py-2.5">
          Cancel
        </Button>
      </div>
    </form>
  );
}
