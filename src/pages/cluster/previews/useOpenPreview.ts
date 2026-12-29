import { openUrl } from "@tauri-apps/plugin-opener";
import { useService } from "@/di";
import { PreviewsService } from "@/services/previews.service";
import { useAction } from "@/lib/useAction";
import { useCluster } from "@/pages/cluster/ClusterLayout";

/** Opens a copy in the browser, with its password in the part of the link that no server sees. */
export function useOpenPreview() {
  const previewsService = useService(PreviewsService);
  const { cluster } = useCluster();
  const { busy, error, run } = useAction();
  return { busy, error, run: (namespace: string) => run(async () => openUrl(await previewsService.link(cluster.id, namespace))) };
}
