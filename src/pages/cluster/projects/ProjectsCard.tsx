import { Link, useNavigate } from "react-router-dom";
import { Button, Card } from "@/components";
import { SectionTitle, StatusBadge, UsageBar, td, th } from "@/components/infra/bits";
import { namespacesOf, worstStatus } from "@/lib/clusterProjects";
import { formatBytes, percent } from "@/lib/format";
import { memoryOf } from "@/lib/sharing";
import { CapacityLine, SharingNotices } from "@/pages/cluster/projects/SharingNotices";
import type { Cluster, NamespaceUse, Sharing, Snapshot } from "@/types";

function Memory({ uses }: { uses: NamespaceUse[] }) {
  if (uses.length === 0) return <span className="text-muted">–</span>;
  const memory = memoryOf(uses);
  const full = [...new Set(uses.flatMap(({ almost_full }) => almost_full))];
  return (
    <>
      {memory ? (
        <UsageBar value={Math.min(100, percent(memory.used, memory.allowed) ?? 100)} label={`${formatBytes(memory.used)} of ${formatBytes(memory.allowed)}`} />
      ) : (
        <span className="text-muted">No limit</span>
      )}
      {full.length > 0 && <span className="text-xs font-medium text-warnink">{`Almost full: ${full.join(", ")}`}</span>}
    </>
  );
}

/** The projects that share a cluster. Each has its own deploys, backups and alerts. */
export function ProjectsCard({ cluster, projects, snapshot, sharing }: { cluster: Cluster; projects: Cluster[]; snapshot: Snapshot; sharing: Sharing | null }) {
  const navigate = useNavigate();
  return (
    <Card flat className="-m-1 overflow-x-auto p-1">
      <SectionTitle
        right={
          <Button size="sm" variant={projects.length > 0 ? "secondary" : undefined} onClick={() => navigate(`/clusters/${cluster.id}/projects/add`)}>
            Add a project
          </Button>
        }
      >
        Projects
      </SectionTitle>
      {projects.length === 0 ? (
        <p className="text-sm text-muted">When several repositories share this cluster, add each as a project. It then has its own deploys, backups and alerts.</p>
      ) : (
        <div className="flex flex-col gap-4">
          {sharing && <SharingNotices sharing={sharing} />}
          <table className="w-full">
            <thead>
              <tr>
                <th className={th}>Project</th>
                <th className={th}>Namespaces</th>
                <th className={th}>Workloads</th>
                <th className={`${th} w-48`}>Memory</th>
                <th className={th}>State</th>
                <th className={th} />
              </tr>
            </thead>
            <tbody>
              {projects.map((project) => {
                const own = snapshot.workloads.filter(({ namespace }) => namespacesOf(project).includes(namespace));
                return (
                  <tr key={project.id} className="border-t border-line">
                    <td className={td}>
                      <Link to={`/clusters/${project.id}`} className="font-medium text-ink hover:underline">
                        {project.name}
                      </Link>
                    </td>
                    <td className={td}>{project.namespaces}</td>
                    <td className={td}>{own.length}</td>
                    <td className={td}>
                      <Memory uses={(sharing?.namespaces ?? []).filter(({ namespace }) => namespacesOf(project).includes(namespace))} />
                    </td>
                    <td className={td}>{own.length > 0 ? <StatusBadge status={worstStatus(own)} /> : "Nothing runs yet"}</td>
                    <td className={`${td} text-right`}>
                      <Button size="sm" variant="secondary" onClick={() => navigate(`/clusters/${project.id}/deploy`)}>
                        Deploy
                      </Button>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
          {sharing && <CapacityLine capacity={sharing.capacity} />}
        </div>
      )}
    </Card>
  );
}
