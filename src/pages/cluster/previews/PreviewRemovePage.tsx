import { useState } from "react";
import { useNavigate, useParams } from "react-router-dom";
import { useService } from "@/di";
import { PreviewsService } from "@/services/previews.service";
import { Button } from "@/components";
import { CommandBlock } from "@/components/CommandBlock";
import { Tag } from "@/components/Tag";
import { Notice, SectionTitle } from "@/components/infra/bits";
import { formatTime } from "@/lib/format";
import { useAction } from "@/lib/useAction";
import { useCluster } from "@/pages/cluster/ClusterLayout";
import { Loading, useLoad } from "@/pages/cluster/config/useLoad";
import { Fact } from "@/pages/cluster/previews/Fact";
import { SubPage } from "@/pages/cluster/SubPage";
import type { PreviewRemoval } from "@/types";

const count = (n: number, one: string, more: string) => (n === 1 ? `1 ${one}` : `${n} ${more}`);

function Removal({ removal, onRemoved }: { removal: PreviewRemoval; onRemoved: () => void }) {
  const previewsService = useService(PreviewsService);
  const { cluster } = useCluster();
  const { busy, error, run } = useAction();
  const [waitsFor, setWaitsFor] = useState<string | null>(null);
  const { copy, programs, volumes } = removal;
  const lost = volumes.filter((volume) => !volume.stays);
  const stays = volumes.filter((volume) => volume.stays);
  const names = (list: typeof volumes) => list.map((volume) => `${volume.claim}, ${volume.size}`).join("; ");

  const remove = () =>
    run(async () => {
      const left = await previewsService.remove(cluster.id, copy.namespace, removal.uid);
      if (left) setWaitsFor(left);
      else onRemoved();
    });

  return (
    <>
      <p className="text-sm text-muted">
        {copy.host}, made {formatTime(copy.created)}
        {copy.by && ` by ${copy.by}`}
      </p>
      <section>
        <SectionTitle>This is deleted for good</SectionTitle>
        <ul>
          <Fact title={count(programs.length, "program", "programs")}>{programs.join(", ")}</Fact>
          <Fact title={count(lost.length, "volume with its files", "volumes with their files")}>{names(lost)}</Fact>
          <Fact title="Address, password and key">The link stops working at once.</Fact>
        </ul>
      </section>
      {stays.length > 0 && (
        <section>
          <SectionTitle>This stays</SectionTitle>
          <ul>
            <Fact title={count(stays.length, "volume", "volumes")} tag={<Tag tone="warn">Stays</Tag>}>
              {names(stays)}. This kind of storage keeps files after a removal. When you do not need them any more, delete the volume yourself,
              after the copy is gone:
            </Fact>
          </ul>
          <CommandBlock>{`kubectl delete pv ${stays.map((volume) => volume.volume).join(" ")}`}</CommandBlock>
        </section>
      )}
      <Notice>
        Production and the other copies are not touched. The app made this namespace itself, and the cluster checks its id again while it
        deletes.
      </Notice>
      {error && <Notice kind="error">{error}</Notice>}
      {waitsFor && <Notice kind="warning">{`It is being removed, but something holds it:\n${waitsFor}`}</Notice>}
      <div>
        <Button variant="danger" loading={busy} onClick={remove}>
          {busy ? "Removing…" : waitsFor ? "Look again" : `Remove ${copy.name}`}
        </Button>
      </div>
    </>
  );
}

export function PreviewRemovePage() {
  const previewsService = useService(PreviewsService);
  const navigate = useNavigate();
  const { cluster } = useCluster();
  const namespace = useParams<{ namespace: string }>().namespace!;
  const { data, error } = useLoad<PreviewRemoval>(() => previewsService.planRemoval(cluster.id, namespace), [cluster.id, namespace]);
  return (
    <SubPage
      title={`Remove ${data?.copy.name ?? namespace}?`}
      back="previews"
      readOnly="This cluster is read-only here, so nothing can be removed."
    >
      {data ? <Removal removal={data} onRemoved={() => navigate(`/clusters/${cluster.id}/previews`, { replace: true })} /> : <Loading error={error} />}
    </SubPage>
  );
}
