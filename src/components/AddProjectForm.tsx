import { useState } from "react";
import { useService } from "@/di";
import { ProjectService } from "@/services/project.service";
import type { CreateProject, Project } from "@/types";
import { Form } from "@/components/Form";
import { ProjectFields } from "@/components/ProjectFields";
import { RepoPicker } from "@/components/RepoPicker";

interface Props {
  serverId: string;
  onProjectAdded: (project: Project) => void;
  onCancel: () => void;
  initialData?: Partial<CreateProject> & { discovered?: boolean };
}

export function AddProjectForm({ serverId, onProjectAdded, onCancel, initialData }: Props) {
  const projectService = useService(ProjectService);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [form, setForm] = useState({
    server_id: serverId,
    name: initialData?.name ?? "",
    repo_url: initialData?.repo_url ?? "",
    branch: initialData?.branch ?? "main",
    deploy_path: initialData?.deploy_path ?? "",
    compose_file: initialData?.compose_file ?? "docker-compose.yml",
    pre_deploy: initialData?.pre_deploy ?? "",
    post_deploy: initialData?.post_deploy ?? "",
  });

  async function handleSubmit() {
    setLoading(true);
    setError(null);

    try {
      const data: CreateProject = {
        ...form,
        repo_url: form.repo_url || undefined,
        pre_deploy: form.pre_deploy || undefined,
        post_deploy: form.post_deploy || undefined,
      };
      const project = await projectService.createProject(data, initialData?.discovered ?? false);
      onProjectAdded(project);
    } catch (e) {
      setError(String(e));
    } finally {
      setLoading(false);
    }
  }

  return (
    <Form
      error={error}
      busy={loading}
      submitText="Add Project"
      busyText="Adding..."
      onSubmit={handleSubmit}
      onCancel={onCancel}
    >
      <ProjectFields
        form={form}
        onChange={setForm}
        repoPicker={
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
        }
      />
    </Form>
  );
}
