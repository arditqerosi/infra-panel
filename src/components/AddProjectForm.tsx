import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { CreateProject, Project } from "@/types";
import { Button } from "@/components/Button";
import { RepoPicker } from "@/components/RepoPicker";
import { TextField } from "@/components/TextField";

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
        <TextField
          value={form.name}
          onChange={(value) => setForm({ ...form, name: value })}
          placeholder="my-app"
          required
        />
      </div>

      <div>
        <label className="block text-sm font-medium text-gray-700 dark:text-gray-300 mb-1">
          Deploy Path
        </label>
        <TextField
          mono
          value={form.deploy_path}
          onChange={(value) => setForm({ ...form, deploy_path: value })}
          placeholder="/opt/my-app"
          required
        />
      </div>

      <div>
        <label className="block text-sm font-medium text-gray-700 dark:text-gray-300 mb-1">
          Repository URL <span className="text-gray-400">(optional)</span>
        </label>
        <TextField
          mono
          value={form.repo_url}
          onChange={(value) => setForm({ ...form, repo_url: value })}
          placeholder="https://github.com/user/repo.git"
        />
        <div className="mt-2">
          <RepoPicker
            onPick={(repo) =>
              setForm({
                ...form,
                repo_url: repo.private ? repo.ssh_url : repo.clone_url,
                branch: repo.default_branch || form.branch,
                name: form.name || repo.name.slice(repo.name.lastIndexOf("/") + 1),
              })
            }
          />
        </div>
      </div>

      {form.repo_url && (
        <div>
          <label className="block text-sm font-medium text-gray-700 dark:text-gray-300 mb-1">
            Branch
          </label>
          <TextField
            mono
            value={form.branch}
            onChange={(value) => setForm({ ...form, branch: value })}
            placeholder="main"
          />
        </div>
      )}

      <div>
        <label className="block text-sm font-medium text-gray-700 dark:text-gray-300 mb-1">
          Compose File
        </label>
        <TextField
          mono
          value={form.compose_file}
          onChange={(value) => setForm({ ...form, compose_file: value })}
          placeholder="docker-compose.yml"
        />
      </div>

      <div>
        <label className="block text-sm font-medium text-gray-700 dark:text-gray-300 mb-1">
          Pre-deploy Command <span className="text-gray-400">(optional)</span>
        </label>
        <TextField
          mono
          value={form.pre_deploy}
          onChange={(value) => setForm({ ...form, pre_deploy: value })}
          placeholder="npm run build"
        />
      </div>

      <div>
        <label className="block text-sm font-medium text-gray-700 dark:text-gray-300 mb-1">
          Post-deploy Command <span className="text-gray-400">(optional)</span>
        </label>
        <TextField
          mono
          value={form.post_deploy}
          onChange={(value) => setForm({ ...form, post_deploy: value })}
          placeholder="docker system prune -f"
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
