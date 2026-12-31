import { useService } from "@/di";
import { GitopsService } from "@/services/gitops.service";
import { PackagesService } from "@/services/packages.service";
import { Modal } from "@/components/infra/Modal";
import { FateNotice } from "@/components/infra/FateNotice";
import { Notice } from "@/components/infra/bits";
import type { Guarded } from "@/lib/gitops";
import { Loading, useLoad } from "@/pages/cluster/config/useLoad";
import { ConfirmChange } from "@/pages/cluster/packages/ConfirmChange";
import type { Cluster, PackageRemoval } from "@/types";

interface Props {
  cluster: Cluster;
  namespace: string;
  name: string;
  guarded: Guarded;
  onClose: () => void;
  onDone: () => void;
}

function Names({ title, names }: { title: string; names: string[] }) {
  if (names.length === 0) return null;
  return (
    <div>
      <h4 className="mb-1 text-sm font-semibold text-ink">{title}</h4>
      <ul className="max-h-48 overflow-auto text-sm text-muted">
        {names.map((name) => (
          <li key={name} className="break-words">
            {name}
          </li>
        ))}
      </ul>
    </div>
  );
}

const volumeName = ({ name, size }: PackageRemoval["volumes"][number]) => (size ? `${name}, ${size}` : name);

export function RemoveModal({ cluster, namespace, name, guarded, onClose, onDone }: Props) {
  const packagesService = useService(PackagesService);
  const gitopsService = useService(GitopsService);
  const { data, error } = useLoad<PackageRemoval>(
    () => packagesService.previewRemoval(cluster.id, namespace, name),
    [cluster.id, namespace, name],
  );
  const lost = data?.volumes.filter((volume) => volume.deleted) ?? [];
  const left = data?.volumes.filter((volume) => !volume.deleted) ?? [];
  return (
    <Modal title={`Remove ${name}`} onClose={onClose}>
      {!data ? (
        <Loading error={error} />
      ) : (
        <div className="flex flex-col gap-5">
          <FateNotice guarded={guarded} change="remove" />
          {lost.length > 0 && (
            <Notice kind="error">{`The files in these volumes are deleted for good:\n${lost.map(volumeName).join("\n")}`}</Notice>
          )}
          {data.namespaces.length > 0 && (
            <Notice kind="error">{`These namespaces go too, with everything in them:\n${data.namespaces.join("\n")}`}</Notice>
          )}
          {data.other_volumes.length > 0 && (
            <Notice kind="warning">
              {`The package does not name these other volumes of the namespace. If one of its programs made them, their files can be deleted too, or stay and use space:\n${data.other_volumes.join("\n")}`}
            </Notice>
          )}
          {data.types.length > 0 && (
            <Notice kind="error">
              {`These object types go too, and with them every object of these types in the whole cluster, whoever made it:\n${data.types.join("\n")}`}
            </Notice>
          )}
          {data.shared && (
            <Notice kind="warning">
              Other programs in the cluster may need this package. If this app copies the state of this cluster (Overview), make a copy
              first.
            </Notice>
          )}
          <Names title={`${data.objects.length} objects are deleted`} names={data.objects} />
          <Names title="Volumes that stay, with their files" names={left.map(volumeName)} />
          <Names title="The package asks to keep these" names={data.kept} />
          <ConfirmChange
            name={name}
            asksName={cluster.environment === "production" || data.shared || data.other_volumes.length > 0 || lost.length > 0}
            submitText={`Remove ${name}`}
            danger
            onConfirm={async ({ confirmed }) => {
              await packagesService.remove(cluster.id, namespace, name, data.revision, confirmed);
              gitopsService.lookForTools(cluster.id).catch(() => {});
              onDone();
            }}
          />
        </div>
      )}
    </Modal>
  );
}
