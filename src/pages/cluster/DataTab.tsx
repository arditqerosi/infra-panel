import { useState } from "react";
import { api } from "@/api";
import { Button, Card, ConfirmModal, Spinner } from "@/components";
import { Notice } from "@/components/infra/bits";
import { useCluster } from "@/pages/cluster/ClusterLayout";
import type { ActionOutput, DataAction } from "@/types";

export function DataTab() {
  const { cluster, profile, profileError } = useCluster();
  const [busy, setBusy] = useState<string | null>(null);
  const [results, setResults] = useState<Record<string, ActionOutput | { error: string }>>({});
  const [ask, setAsk] = useState<DataAction | null>(null);

  async function run(action: DataAction) {
    setBusy(action.id);
    try {
      const output = await api.runDataAction(cluster.id, action.id);
      setResults((old) => ({ ...old, [action.id]: output }));
    } catch (e) {
      setResults((old) => ({ ...old, [action.id]: { error: String(e) } }));
    } finally {
      setBusy(null);
    }
  }

  if (profileError) return <Notice kind="warning">Data actions come from the stack's profile: {profileError}</Notice>;
  if (!profile) return <Spinner />;
  const actions = profile.profile.data;
  if (actions.length === 0) return <Notice>The profile offers no data actions (its `data` section is empty).</Notice>;

  return (
    <div className="flex flex-col gap-4">
      {actions.map((action) => {
        const result = results[action.id];
        return (
          <Card key={action.id} className="p-5 hover:!transform-none">
            <div className="flex items-center gap-3">
              <div>
                <p className="font-semibold text-gray-800 dark:text-white">
                  {action.name}
                  {action.write && <span className="ml-2 text-xs px-2 py-0.5 rounded-full bg-amber-500 text-white">changes data</span>}
                </p>
                {action.description && <p className="text-sm text-gray-600 dark:text-gray-300">{action.description}</p>}
                <p className="text-xs text-gray-500 dark:text-gray-400">
                  {action.kind === "exec" ? "runs inside a pod" : "runs where the deploy runs"}
                </p>
              </div>
              <Button
                className="ml-auto"
                variant={action.write ? "danger" : "primary"}
                loading={busy === action.id}
                disabled={action.write && cluster.read_only}
                onClick={() => (action.write ? setAsk(action) : run(action))}
              >
                Run
              </Button>
            </div>
            {result && "error" in result && (
              <div className="mt-3">
                <Notice kind="error">{result.error}</Notice>
              </div>
            )}
            {result && "output" in result && (
              <pre
                className={`mt-3 max-h-96 overflow-auto rounded-xl p-3 font-mono text-xs leading-5 whitespace-pre ${result.ok ? "" : "ring-2 ring-red-500"}`}
                style={{ backgroundColor: "#1a1b26", color: "#a9b1d6" }}
              >
                {result.output || "(no output)"}
              </pre>
            )}
          </Card>
        );
      })}
      {ask && (
        <ConfirmModal
          open
          danger
          title={`Run "${ask.name}" on ${cluster.name}?`}
          message={`This action changes data.${cluster.environment === "production" ? " This is PRODUCTION." : ""}`}
          confirmText="Run"
          onConfirm={() => {
            run(ask);
            setAsk(null);
          }}
          onCancel={() => setAsk(null)}
        />
      )}
    </div>
  );
}
