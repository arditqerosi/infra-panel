import { useEffect, useState } from "react";
import { useService } from "@/di";
import { ProjectService } from "@/services/project.service";
import { Button } from "@/components/Button";
import { codeColors } from "@/components/CodeArea";
import { ConfirmModal } from "@/components/ConfirmModal";
import { Pagination } from "@/components/Pagination";
import { Spinner } from "@/components/Spinner";
import { Modal } from "@/components/infra/Modal";
import { Notice, StatusBadge, td, th } from "@/components/infra/bits";
import { formatAge, formatTime } from "@/lib/format";
import { usePaged } from "@/lib/usePaged";
import type { Deployment, Project } from "@/types";

interface Props {
  project: Project;
  onClose: () => void;
  /** A rollback began. */
  onStarted: (deployment: Deployment) => void;
}

function duration(deployment: Deployment): string {
  if (!deployment.finished_at) return "–";
  const seconds = (new Date(deployment.finished_at).getTime() - new Date(deployment.started_at).getTime()) / 1000;
  return seconds < 60 ? `${Math.round(seconds)}s` : `${Math.floor(seconds / 60)}m ${Math.round(seconds % 60)}s`;
}

export function DeployHistoryModal({ project, onClose, onStarted }: Props) {
  const projectService = useService(ProjectService);
  const [deployments, setDeployments] = useState<Deployment[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [openId, setOpenId] = useState<string | null>(null);
  const [target, setTarget] = useState<string | null>(null);
  const pages = usePaged(deployments ?? [], 10);

  useEffect(() => {
    projectService.listDeployments(project.id).then(setDeployments).catch((e) => setError(String(e)));
  }, [project.id]);

  return (
    <Modal title={`Deploys · ${project.name}`} onClose={onClose} wide>
      {error ? (
        <Notice kind="error">{error}</Notice>
      ) : !deployments ? (
        <Spinner />
      ) : deployments.length === 0 ? (
        <p className="text-sm text-muted">Not deployed from this app yet.</p>
      ) : (
        <table className="w-full">
          <thead>
            <tr>
              <th className={th}>Status</th>
              <th className={th}>Commit</th>
              <th className={th}>Started</th>
              <th className={th}>Took</th>
              <th className={th} />
            </tr>
          </thead>
          {pages.shown.map((deployment) => (
            <tbody key={deployment.id} className="border-t border-line">
              <tr>
                <td className={td}>
                  <StatusBadge status={deployment.status} />
                </td>
                <td className={`${td} font-mono text-xs`}>{deployment.commit_hash?.slice(0, 10) ?? "–"}</td>
                <td className={td} title={formatTime(deployment.started_at)}>
                  {formatAge(deployment.started_at)} ago
                </td>
                <td className={td}>{duration(deployment)}</td>
                <td className={`${td} text-right`}>
                  <Button
                    size="sm"
                    variant="secondary"
                    active={openId === deployment.id}
                    disabled={!deployment.log}
                    onClick={() => setOpenId(openId === deployment.id ? null : deployment.id)}
                  >
                    Log
                  </Button>{" "}
                  {project.repo_url && project.deployed_by === "app" && deployment.status === "success" && deployment.commit_hash && (
                    <Button size="sm" variant="danger" onClick={() => setTarget(deployment.commit_hash!)}>
                      Roll back to this
                    </Button>
                  )}
                </td>
              </tr>
              {openId === deployment.id && (
                <tr>
                  <td colSpan={5} className="px-3 pb-3">
                    <pre
                      className="max-h-96 overflow-auto rounded-2xl p-4 font-mono text-xs leading-5 whitespace-pre-wrap"
                      style={codeColors}
                    >
                      {deployment.log}
                    </pre>
                  </td>
                </tr>
              )}
            </tbody>
          ))}
        </table>
      )}
      <Pagination {...pages.pager} />
      <ConfirmModal
        open={!!target}
        danger
        title={`Roll ${project.name} back to ${target?.slice(0, 10) ?? ""}?`}
        message={`Its containers are stopped and started again with that commit's code. Data, volumes and migrations are not undone: a database goes back with a restore under Backups.${project.auto_deploy ? " Auto-deploy is turned off, or it would put the newer commit back." : ""}`}
        confirmText="Roll back"
        onConfirm={() => {
          if (target) projectService.rollbackDeploy(project.id, target).then(onStarted).catch((e) => setError(String(e)));
          setTarget(null);
        }}
        onCancel={() => setTarget(null)}
      />
    </Modal>
  );
}
