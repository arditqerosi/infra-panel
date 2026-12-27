import { useEffect, useState } from "react";
import { useParams, useNavigate } from "react-router-dom";
import { useService } from "@/di";
import { ProjectService } from "@/services/project.service";
import { ServerService } from "@/services/server.service";
import type { Server } from "@/types";
import { Loading } from "@/components/Loading";
import { PageHeader, Button, Card, TextField } from "@/components";
import { Form } from "@/components/Form";
import { ProjectEnvPanel } from "@/components/ProjectEnvPanel";
import { ProjectFields } from "@/components/ProjectFields";
import { ProjectBackupFields } from "@/pages/project/ProjectBackupFields";
import { ProjectDeployFields } from "@/pages/project/ProjectDeployFields";
import { EMPTY_PROJECT, type ProjectForm } from "@/pages/project/projectForm";

export function EditProjectPage() {
  const projectService = useService(ProjectService);
  const serverService = useService(ServerService);
  const { id, projectId } = useParams<{ id: string; projectId: string }>();
  const navigate = useNavigate();
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [form, setForm] = useState<ProjectForm>(EMPTY_PROJECT);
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

  async function handleSubmit() {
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
    return <Loading />;
  }

  return (
    <div className="max-w-2xl">
      <Button variant="secondary" onClick={() => navigate(`/servers/${id}`)} className="mb-6">
        Back
      </Button>

      <PageHeader title="Edit project" />
      <Card flat>
        <Form
          error={error}
          busy={saving}
          submitText="Save Changes"
          busyText="Saving..."
          onSubmit={handleSubmit}
          onCancel={() => navigate(`/servers/${id}`)}
        >
          <ProjectFields form={form} onChange={setForm} />
          <TextField
            label="Environment"
            note="optional"
            value={form.environment}
            onChange={(environment) => setForm({ ...form, environment })}
            placeholder="production"
          />
          <ProjectDeployFields form={form} byCi={byCi} onChange={setForm} />
          <ProjectBackupFields form={form} otherServers={servers.filter((server) => server.id !== id)} onChange={setForm} />
        </Form>
      </Card>

      <Card flat className="mt-10 border-t border-line pt-8">
        <ProjectEnvPanel projectId={projectId!} />
      </Card>
    </div>
  );
}
