import { useEffect, useState } from "react";
import { useService } from "@/di";
import { ProjectService } from "@/services/project.service";
import { ServerService } from "@/services/server.service";
import { Button } from "@/components/Button";
import { Select } from "@/components/Select";
import { TextField } from "@/components/TextField";
import { Modal } from "@/components/infra/Modal";
import { Notice } from "@/components/infra/bits";
import type { Project, Server } from "@/types";

interface Props {
  project: Project;
  onAdded: (project: Project) => void;
  onClose: () => void;
}

/** Copies a project into another environment: its own server, folder, branch and variables. */
export function AddEnvironmentModal({ project, onAdded, onClose }: Props) {
  const projectService = useService(ProjectService);
  const serverService = useService(ServerService);
  const [servers, setServers] = useState<Server[]>([]);
  const [form, setForm] = useState({
    environment: "",
    server_id: project.server_id,
    branch: project.branch,
    deploy_path: project.deploy_path,
    compose_file: project.compose_file,
  });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const samePlace = form.server_id === project.server_id && form.deploy_path.trim() === project.deploy_path;

  useEffect(() => {
    serverService.listServers().then(setServers).catch((e) => setError(String(e)));
  }, []);

  async function add(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      onAdded(
        await projectService.createProject({
          ...form,
          name: project.name,
          environment: form.environment.trim(),
          repo_url: project.repo_url ?? undefined,
          pre_deploy: project.pre_deploy ?? undefined,
          post_deploy: project.post_deploy ?? undefined,
        }),
      );
    } catch (e) {
      setError(String(e));
      setBusy(false);
    }
  }

  return (
    <Modal title={`New environment · ${project.name}`} onClose={onClose}>
      <form onSubmit={add} className="flex flex-col gap-4">
        <TextField
          label="Environment"
          placeholder="staging"
          value={form.environment}
          onChange={(environment) => setForm({ ...form, environment })}
          required
        />
        <Select
          label="Server"
          value={form.server_id}
          onChange={(server_id) => setForm({ ...form, server_id })}
          options={servers.map((server) => ({ value: server.id, label: server.name }))}
        />
        <TextField
          mono
          label="Deploy path"
          value={form.deploy_path}
          onChange={(deploy_path) => setForm({ ...form, deploy_path })}
          hint={samePlace ? "Choose another folder or server: this one belongs to the original." : "The repository must already be cloned there."}
          required
        />
        <TextField mono label="Branch" value={form.branch} onChange={(branch) => setForm({ ...form, branch })} required />
        <TextField
          mono
          label="Compose file"
          value={form.compose_file}
          onChange={(compose_file) => setForm({ ...form, compose_file })}
          required
        />
        {error && <Notice kind="error">{error}</Notice>}
        <Button type="submit" loading={busy} disabled={samePlace}>
          Add environment
        </Button>
      </form>
    </Modal>
  );
}
