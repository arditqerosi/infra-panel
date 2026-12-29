import type { ReactNode } from "react";
import { useNavigate } from "react-router-dom";
import { Button } from "@/components";
import { Notice, SectionTitle } from "@/components/infra/bits";
import { useCluster } from "@/pages/cluster/ClusterLayout";

interface Props {
  title: string;
  about?: ReactNode;
  /** Under `packages/`; without it the list of packages. */
  back?: string;
  children: ReactNode;
}

/** A page that changes packages. A read-only cluster shows only why it cannot. */
export function PackagePage({ title, about, back = "", children }: Props) {
  const navigate = useNavigate();
  const { cluster } = useCluster();
  return (
    <div className="flex flex-col gap-8">
      <div>
        <SectionTitle
          right={
            <Button size="sm" variant="secondary" onClick={() => navigate(`/clusters/${cluster.id}/packages${back}`)}>
              Back
            </Button>
          }
        >
          {title}
        </SectionTitle>
        {about && <p className="text-sm text-muted">{about}</p>}
      </div>
      {cluster.read_only ? <Notice>This cluster is read-only here, so its packages cannot be changed.</Notice> : children}
    </div>
  );
}
