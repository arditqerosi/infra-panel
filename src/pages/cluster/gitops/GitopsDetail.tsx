import { useState } from "react";
import { useService } from "@/di";
import { GitopsService } from "@/services/gitops.service";
import { Button } from "@/components";
import { Form } from "@/components/Form";
import { TextField } from "@/components/TextField";
import { FateNotice } from "@/components/infra/FateNotice";
import { Modal } from "@/components/infra/Modal";
import { Notice } from "@/components/infra/bits";
import { formatTime } from "@/lib/format";
import { useAction } from "@/lib/useAction";
import { useGuard } from "@/lib/useGuard";
import { StateTags } from "@/pages/cluster/gitops/StateTags";
import type { Cluster, GitopsObject } from "@/types";

type Act = "sync" | "pause" | "resume";

interface Props {
  cluster: Cluster;
  item: GitopsObject;
  onClose: () => void;
  onChanged: () => void;
}

/** What is asked before it is done. */
function question(act: Act, item: GitopsObject): string {
  if (act === "pause") return `${item.tool} stops deploying new commits of ${item.name}, and no longer puts back what somebody changes by hand. What runs goes on.`;
  if (act === "resume") return `${item.tool} deploys the newest commit of ${item.name} again by itself, and can put back what was changed by hand in the meantime.`;
  if (item.kind === "HelmRelease") return `${item.tool} looks for a newer version now, and installs it if there is one.`;
  const gone = item.prunes ? " What git no longer has is deleted." : " What git no longer has stays.";
  return `${item.tool} applies the newest commit now, also over changes made by hand.${gone}`;
}

function Fact({ title, children }: { title: string; children: string }) {
  return (
    <div>
      <dt className="text-xs text-muted">{title}</dt>
      <dd className="text-sm text-ink break-words">{children}</dd>
    </div>
  );
}

function Confirm({ cluster, item, act, onDone, onCancel }: { cluster: Cluster; item: GitopsObject; act: Act; onDone: (said: string) => void; onCancel: () => void }) {
  const gitopsService = useService(GitopsService);
  const { busy, error, run } = useAction();
  const [confirmed, setConfirmed] = useState("");
  // The object can come from git itself, and then its own tool undoes a pause.
  const guards = act !== "sync" && item.parent !== null;
  const guarded = useGuard(guards ? () => gitopsService.guardObject(cluster.id, item.kind, item.namespace, item.name) : null, [act, guards]);
  const asksName = cluster.environment === "production";
  const titles: Record<Act, string> = { sync: "Sync now", pause: "Pause", resume: "Resume" };

  async function go() {
    onDone(act === "sync" ? await gitopsService.sync(cluster.id, item, confirmed) : await gitopsService.pause(cluster.id, item, act === "pause", confirmed));
  }

  return (
    <Form className="flex flex-col gap-4 rounded-2xl border border-line p-4" error={error} onSubmit={() => run(go)}>
      <p className="text-sm text-ink">{question(act, item)}</p>
      <FateNotice guarded={guarded} change={item.kind === "Application" ? "auto_sync" : "suspend"} />
      {asksName && <TextField label={`Type ${item.name} to confirm`} value={confirmed} onChange={setConfirmed} />}
      <div className="flex gap-2">
        <Button size="sm" type="submit" loading={busy} disabled={asksName && confirmed !== item.name}>
          {titles[act]}
        </Button>
        <Button size="sm" type="button" variant="secondary" disabled={busy} onClick={onCancel}>
          Cancel
        </Button>
      </div>
    </Form>
  );
}

export function GitopsDetail({ cluster, item, onClose, onChanged }: Props) {
  const [act, setAct] = useState<Act | null>(null);
  const [said, setSaid] = useState<string | null>(null);
  const outside = item.outside.length > 0;
  const canAct = !cluster.read_only && !outside;
  const pauseAct = item.paused ? "resume" : "pause";
  const reasons = canAct ? [...new Set([item.no_sync, item.no_pause])].filter((reason) => reason !== null) : [];

  function ask(next: Act) {
    setSaid(null);
    setAct(next);
  }

  return (
    <Modal title={`${item.kind} · ${item.namespace}/${item.name}`} onClose={onClose} wide>
      <div className="flex flex-col gap-5">
        <div className="flex flex-wrap items-center gap-3">
          <StateTags item={item} />
          {item.words && <span className="text-sm text-muted">{item.words}</span>}
          {canAct && (
            <div className="flex gap-2 sm:ml-auto">
              <Button size="sm" disabled={item.no_sync !== null} onClick={() => ask("sync")}>
                Sync now
              </Button>
              <Button size="sm" variant="secondary" disabled={item.no_pause !== null} onClick={() => ask(pauseAct)}>
                {item.paused ? "Resume" : "Pause"}
              </Button>
            </div>
          )}
        </div>
        {reasons.length > 0 && <p className="text-sm text-muted">{reasons.join(" ")}</p>}
        {act && (
          <Confirm
            key={act}
            cluster={cluster}
            item={item}
            act={act}
            onCancel={() => setAct(null)}
            onDone={(text) => {
              setAct(null);
              setSaid(text);
              onChanged();
            }}
          />
        )}
        {said && <Notice kind="success">{said}</Notice>}
        {item.error && <Notice kind="error">{item.error}</Notice>}
        {outside && (
          <Notice>{`It also writes outside the namespaces shown here, so it can only be changed where the whole cluster is shown. Outside:\n${item.outside.join("\n")}`}</Notice>
        )}
        {item.elsewhere && <Notice>{`It writes to another cluster: ${item.elsewhere}.`}</Notice>}
        {item.sources.map((source, index) => (
          <div key={index} className="flex flex-col gap-3">
            <dl className="grid gap-3 sm:grid-cols-3">
              <Fact title={`Source (${source.kind})`}>{source.address ?? "Not known"}</Fact>
              <Fact title={item.kind === "HelmRelease" ? "Chart" : "Folder or chart"}>{source.path ?? "–"}</Fact>
              <Fact title="Wanted version">{source.wanted ?? "The newest"}</Fact>
            </dl>
            {source.problem && <Notice kind="error">{`The source has a problem: ${source.problem}`}</Notice>}
          </div>
        ))}
        <dl className="grid gap-3 sm:grid-cols-3">
          <Fact title="Deployed version">{item.revision ?? "Nothing yet"}</Fact>
          <Fact title="Deployed">{item.deployed_at ? formatTime(item.deployed_at) : "–"}</Fact>
          <Fact title="Syncs">{item.by_hand ? "When somebody starts it" : item.paused ? "By itself, paused now" : "By itself"}</Fact>
          <Fact title="Writes into">{item.namespaces.join(", ") || "Not known yet"}</Fact>
          {item.parent && <Fact title="Comes from">{item.parent}</Fact>}
        </dl>
        <p className="text-sm text-muted">There is no "go back" here: undo the commit in git, and {item.tool} deploys the older version.</p>
      </div>
    </Modal>
  );
}
