import type { ReactNode } from "react";
import { TextField } from "@/components/TextField";

interface ProjectBasics {
  name: string;
  deploy_path: string;
  repo_url: string;
  branch: string;
  compose_file: string;
  pre_deploy: string;
  post_deploy: string;
}

interface Props<T extends ProjectBasics> {
  form: T;
  onChange: (form: T) => void;
  /** Under the repository, such as a way to pick one. */
  repoPicker?: ReactNode;
}

/** The fields every project has, to add one or to change it. */
export function ProjectFields<T extends ProjectBasics>({ form, onChange, repoPicker }: Props<T>) {
  const set = (change: Partial<ProjectBasics>) => onChange({ ...form, ...change });

  return (
    <>
      <TextField label="Project Name" value={form.name} onChange={(name) => set({ name })} placeholder="my-app" required />
      <TextField label="Deploy Path" mono value={form.deploy_path} onChange={(deploy_path) => set({ deploy_path })} placeholder="/opt/my-app" required />
      <TextField
        label="Repository URL"
        note="optional"
        mono
        value={form.repo_url}
        onChange={(repo_url) => set({ repo_url })}
        placeholder="https://github.com/user/repo.git"
      />
      {repoPicker}
      {form.repo_url && <TextField label="Branch" mono value={form.branch} onChange={(branch) => set({ branch })} placeholder="main" />}
      <TextField label="Compose File" mono value={form.compose_file} onChange={(compose_file) => set({ compose_file })} placeholder="docker-compose.yml" />
      <TextField label="Pre-deploy Command" note="optional" mono value={form.pre_deploy} onChange={(pre_deploy) => set({ pre_deploy })} placeholder="npm run build" />
      <TextField
        label="Post-deploy Command"
        note="optional"
        mono
        value={form.post_deploy}
        onChange={(post_deploy) => set({ post_deploy })}
        placeholder="docker system prune -f"
      />
    </>
  );
}
