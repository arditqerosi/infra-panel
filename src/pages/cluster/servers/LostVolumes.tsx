import { BackUpVolumes } from "@/components/BackUpVolumes";
import { Notice } from "@/components/infra/bits";
import { StartEmptyChoice } from "@/pages/cluster/servers/StartEmptyChoice";
import { formatBytes } from "@/lib/format";
import type { LostVolume } from "@/types";

interface Props {
  clusterId: string;
  server: string;
  volumes: LostVolume[];
  startEmpty: boolean;
  onStartEmpty: (startEmpty: boolean) => void;
  onBusy: (busy: boolean) => void;
}

/** The data that goes with a server: saving it first, and what its apps do afterwards. */
export function LostVolumes({ clusterId, server, volumes, startEmpty, onStartEmpty, onBusy }: Props) {
  return (
    <>
      <Notice kind="error">
        {`This data is only on ${server} and is deleted:\n${volumes.map(({ claim, size }) => `${claim}, up to ${formatBytes(size)}`).join("\n")}`}
      </Notice>
      <BackUpVolumes clusterId={clusterId} claims={volumes.map(({ claim }) => claim)} onBusy={onBusy} />
      <StartEmptyChoice volumes={volumes} startEmpty={startEmpty} onStartEmpty={onStartEmpty} />
    </>
  );
}
