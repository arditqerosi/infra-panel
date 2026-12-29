import { openUrl } from "@tauri-apps/plugin-opener";
import { Button } from "@/components/Button";
import { Card } from "@/components/Card";
import { Tag } from "@/components/Tag";
import { Notice } from "@/components/infra/bits";
import { useAction } from "@/lib/useAction";
import { canConnect, PROGRAMS } from "@/lib/vpnPrograms";
import type { VpnClient } from "@/types";

interface Props {
  clients: VpnClient[];
  looking: boolean;
  onLook: () => void;
  onLater: () => void;
}

/** No program on this computer can connect yet. */
export function ProgramStep({ clients, looking, onLook, onLater }: Props) {
  const { error, run } = useAction();
  return (
    <div className="flex flex-col gap-6">
      <Notice kind="warning">
        No program that can connect to your gateway was found on this computer. Install one, then press "I installed one". The app installs nothing on your computer by itself.
      </Notice>
      {error && <Notice kind="error">{error}</Notice>}
      {clients.map(({ program, installed }) => {
        const { name, about, download, recommended } = PROGRAMS[program];
        return (
          <Card key={program} className="p-6">
            <div className="flex flex-wrap items-center justify-between gap-4">
              <div className="min-w-0 flex-1">
                <div className="flex flex-wrap items-center gap-2">
                  <h3 className="font-semibold text-ink">{name}</h3>
                  {recommended && <Tag tone="busy">Recommended</Tag>}
                  <Tag tone="idle">{installed ? "Installed" : "Not installed"}</Tag>
                </div>
                <p className="mt-1 text-sm text-muted">{about}</p>
              </div>
              {canConnect(program) && (
                <Button variant="secondary" onClick={() => run(() => openUrl(download))}>
                  Open the download page
                </Button>
              )}
            </div>
          </Card>
        );
      })}
      <div className="flex flex-wrap gap-3">
        <Button loading={looking} onClick={onLook}>
          I installed one
        </Button>
        <Button variant="secondary" onClick={onLater}>
          Do this later
        </Button>
      </div>
    </div>
  );
}
