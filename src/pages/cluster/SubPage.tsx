import type { ReactNode } from "react";
import { useNavigate } from "react-router-dom";
import { Button } from "@/components";
import { Notice, SectionTitle } from "@/components/infra/bits";
import { useCluster } from "@/pages/cluster/ClusterLayout";

interface Props {
  title: ReactNode;
  about?: ReactNode;
  /** Under the cluster's own address, such as `packages`. */
  back: string;
  /** Shown in place of the page on a read-only cluster. Without it the page only shows things. */
  readOnly?: string;
  children: ReactNode;
}

/** A page below a tab of a cluster. */
export function SubPage({ title, about, back, readOnly, children }: Props) {
  const navigate = useNavigate();
  const { cluster } = useCluster();
  return (
    <div className="flex flex-col gap-8">
      <div>
        <SectionTitle
          right={
            <Button size="sm" variant="secondary" onClick={() => navigate(`/clusters/${cluster.id}/${back}`)}>
              Back
            </Button>
          }
        >
          {title}
        </SectionTitle>
        {about && <p className="text-sm text-muted">{about}</p>}
      </div>
      {cluster.read_only && readOnly ? <Notice>{readOnly}</Notice> : children}
    </div>
  );
}
