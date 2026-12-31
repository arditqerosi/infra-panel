import { useState } from "react";
import { useService } from "@/di";
import { ClusterObjectsService } from "@/services/cluster-objects.service";
import { Button, Pagination } from "@/components";
import { SearchInput } from "@/components/SearchInput";
import { td, th } from "@/components/infra/bits";
import { formatBytes } from "@/lib/format";
import { usePaged } from "@/lib/usePaged";
import { ConfigMapModal } from "@/pages/cluster/config/ConfigMapModal";
import { Loading, useLoad } from "@/pages/cluster/config/useLoad";
import type { ConfigMapInfo } from "@/types";

export function ConfigMaps({ clusterId, readOnly }: { clusterId: string; readOnly: boolean }) {
  const clusterObjectsService = useService(ClusterObjectsService);
  const [round, setRound] = useState(0);
  const { data, error } = useLoad<ConfigMapInfo[]>(() => clusterObjectsService.listConfigMaps(clusterId), [clusterId, round]);
  const [open, setOpen] = useState<{ map: ConfigMapInfo; firstKey?: string } | null>(null);
  const pages = usePaged(data ?? []);
  if (!data) return <Loading error={error} />;
  return (
    <>
      <SearchInput className="w-64 mb-3" placeholder="Search config maps" value={pages.search} onChange={pages.setSearch} />
      <table className="w-full">
        <thead>
          <tr>
            <th className={th}>ConfigMap</th>
            <th className={th}>Keys (click to read)</th>
            <th className={th}></th>
          </tr>
        </thead>
        <tbody>
          {pages.shown.map((map) => (
            <tr key={`${map.namespace}/${map.name}`} className="border-t border-line">
              <td className={td}>
                <span className="font-medium">{map.name}</span>
                {map.managed_by && <span className="ml-2 text-xs text-muted">managed by {map.managed_by}</span>}
                <span className="block text-xs text-muted">{map.namespace}</span>
              </td>
              <td className={td}>
                {map.keys.map((key) => (
                  <Button
                    key={key.name}
                    size="sm"
                    variant="secondary"
                    className="mr-2 mb-1 font-mono"
                    onClick={() => setOpen({ map, firstKey: key.name })}
                  >
                    {key.name} ({formatBytes(key.bytes)})
                  </Button>
                ))}
              </td>
              <td className={`${td} text-right`}>
                <Button size="sm" variant="secondary" onClick={() => setOpen({ map })}>
                  Open
                </Button>
              </td>
            </tr>
          ))}
        </tbody>
      </table>
      <Pagination {...pages.pager} />
      {open && (
        <ConfigMapModal
          clusterId={clusterId}
          namespace={open.map.namespace}
          name={open.map.name}
          firstKey={open.firstKey}
          managed={!!open.map.managed_by}
          readOnly={readOnly}
          onClose={(changed) => {
            setOpen(null);
            if (changed) setRound(round + 1);
          }}
        />
      )}
    </>
  );
}
