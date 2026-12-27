import { Button, Select } from "@/components";
import type { ProjectForm } from "@/pages/project/projectForm";
import type { DeployedBy } from "@/types";

interface ProjectDeployFieldsProps {
  form: ProjectForm;
  byCi: boolean;
  onChange: (form: ProjectForm) => void;
}

/** Who deploys a project that has a repository, and when. */
export function ProjectDeployFields({ form, byCi, onChange }: ProjectDeployFieldsProps) {
  return (
    <>
      {form.repo_url && (
        <Select
          label="Deployed by"
          value={form.deployed_by}
          onChange={(value) => onChange({ ...form, deployed_by: value as DeployedBy })}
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
            onClick={() => onChange({ ...form, only_when_ci_passed: !form.only_when_ci_passed })}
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
            onClick={() => onChange({ ...form, auto_deploy: !form.auto_deploy })}
          >
            Auto-deploy: {form.auto_deploy ? "on" : "off"}
          </Button>
          <p className="text-sm text-muted">
            Deploys a new commit on {form.branch} within about a minute, while this app runs. A closed window is fine.
          </p>
        </div>
      )}
    </>
  );
}
