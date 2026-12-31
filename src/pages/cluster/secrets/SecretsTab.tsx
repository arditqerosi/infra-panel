import { useEffect, useState } from "react";
import { useNavigate } from "react-router-dom";
import { useService } from "@/di";
import { EnvFilesService } from "@/services/env-files.service";
import { Button } from "@/components";
import { CommandBlock } from "@/components/CommandBlock";
import { SearchInput } from "@/components/SearchInput";
import { Notice, SectionTitle } from "@/components/infra/bits";
import { openNames, searchFiles } from "@/lib/envFiles";
import { useCluster } from "@/pages/cluster/ClusterLayout";
import type { TerminalState } from "@/pages/cluster/TerminalTab";
import { Loading } from "@/pages/cluster/config/useLoad";
import { SecretFile } from "@/pages/cluster/secrets/SecretFile";
import { SetValueModal } from "@/pages/cluster/secrets/SetValueModal";
import type { Cluster, EnvFile, EnvFiles, EnvName } from "@/types";

const EXAMPLE = `secrets:
  folder: infra/k8s/prod/secrets
  templates: infra/k8s/dev/secrets`;

function howMany(files: EnvFile[]): string {
  if (!files.some((file) => file.has_template)) return "Without templates the page cannot say which names are missing.";
  const open = files.reduce((sum, file) => sum + openNames(file).length, 0);
  if (open === 0) return "Every name that a template asks for has a value.";
  return `${open} ${open === 1 ? "name has" : "names have"} no value yet.`;
}

/** The passwords of a project, in the env files that its profile names. */
export function SecretsTab() {
  const { cluster, profile, profileError } = useCluster();
  if (!profile) return <Loading error={profileError} />;
  if (profile.profile.secrets) return <Secrets key={cluster.id} cluster={cluster} />;
  return (
    <div className="flex max-w-3xl flex-col gap-4">
      <SectionTitle>Secrets</SectionTitle>
      <p className="text-sm text-muted">
        This page shows the env files with the passwords of a project. Its profile does not say where they are. Add the folder to {cluster.profile_path}, and
        commit it:
      </p>
      <CommandBlock>{EXAMPLE}</CommandBlock>
    </div>
  );
}

function Secrets({ cluster }: { cluster: Cluster }) {
  const envFilesService = useService(EnvFilesService);
  const navigate = useNavigate();
  const [files, setFiles] = useState<EnvFiles | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [round, setRound] = useState(0);
  const [search, setSearch] = useState("");
  const [editing, setEditing] = useState<{ file: EnvFile; name: EnvName } | null>(null);
  const [saved, setSaved] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    setError(null);
    envFilesService.list(cluster.id).then(
      (found) => !cancelled && setFiles(found),
      (e) => !cancelled && setError(String(e)),
    );
    return () => {
      cancelled = true;
    };
  }, [cluster.id, round]);

  if (!files) return <Loading error={error} />;

  const shown = searchFiles(files.files, search);
  const typed: TerminalState | null = files.create && !cluster.read_only ? { typed: files.create } : null;
  return (
    <section className="flex flex-col gap-4">
      <SectionTitle
        right={
          <div className="flex flex-wrap items-center gap-2">
            {files.files.length > 0 && <SearchInput className="w-56" placeholder="Search names" value={search} onChange={setSearch} />}
            <Button variant="secondary" onClick={() => setRound(round + 1)}>
              Reload
            </Button>
          </div>
        }
      >
        Secrets
      </SectionTitle>
      <p className="max-w-3xl text-sm text-muted">
        The env files in <span className="font-mono text-ink break-all">{files.folder}</span> on {files.on}. A deploy makes the Secrets of the cluster from
        them, so a change reaches the apps with the next deploy. The app keeps no value. {files.files.length > 0 && !files.templates_missing && howMany(files.files)}
      </p>
      {error && <Notice kind="error">{error}</Notice>}
      {saved && <Notice kind="success">{saved}</Notice>}
      {cluster.read_only && <Notice>This cluster is read-only in this panel, so no value can be shown or changed.</Notice>}
      {files.folder_missing && (
        <Notice kind="warning">
          {`There is no folder ${files.folder} in the repository on ${files.on}. If the name is wrong, correct it in ${cluster.profile_path}. If it is right, make the folder there: git does not keep an empty one.`}
        </Notice>
      )}
      {files.templates_missing && (
        <Notice kind="warning">The folder with the templates is not in the repository, so the page cannot say which names are missing.</Notice>
      )}
      {files.skipped && (
        <Notice kind="warning">Some files are not shown: their names have other characters than letters, digits, dots, hyphens and underscores.</Notice>
      )}
      {typed && (
        <Notice>
          <div className="flex flex-wrap items-center gap-3">
            <span className="min-w-0 flex-1">Files are missing, and the project has a script that makes them. It opens in the terminal, where you start it with Enter.</span>
            <Button size="sm" onClick={() => navigate(`/clusters/${cluster.id}/terminal`, { state: typed })}>
              Open in the terminal
            </Button>
          </div>
        </Notice>
      )}
      {files.files.length === 0 && !files.folder_missing && <p className="text-sm text-muted">The folder has no .env files.</p>}
      {files.files.length > 0 && shown.length === 0 && <p className="text-sm text-muted">No file and no name contains this.</p>}
      {shown.map((file) => (
        <SecretFile
          key={`${cluster.id}/${file.name}`}
          cluster={cluster}
          all={files}
          file={file}
          onSet={(name) => {
            setSaved(null);
            setEditing({ file, name });
          }}
        />
      ))}
      {editing && (
        <SetValueModal
          cluster={cluster}
          file={editing.file}
          name={editing.name}
          onClose={() => {
            setEditing(null);
            // After an error too: the file can be another one by now.
            setRound(round + 1);
          }}
          onSaved={() => {
            setSaved(`${editing.name.name} is saved in ${editing.file.name}. It reaches the apps with the next deploy.`);
            setEditing(null);
            setRound(round + 1);
          }}
        />
      )}
    </section>
  );
}
