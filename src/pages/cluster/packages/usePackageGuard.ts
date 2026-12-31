import { useService } from "@/di";
import { useGuard } from "@/lib/useGuard";
import { GitopsService } from "@/services/gitops.service";

export function usePackageGuard(clusterId: string, namespace: string, name: string) {
  const gitopsService = useService(GitopsService);
  return useGuard(() => gitopsService.guardPackage(clusterId, namespace, name), [clusterId, namespace, name]);
}
