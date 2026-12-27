import { useCallback, useEffect, useState } from "react";
import { useService } from "@/di";
import { CommandService } from "@/services/command.service";
import { Button } from "@/components/Button";
import { Card } from "@/components/Card";
import { ConfirmModal } from "@/components/ConfirmModal";
import { RunCommandModal } from "@/components/RunCommandModal";
import { TextField } from "@/components/TextField";
import { Notice, SectionTitle } from "@/components/infra/bits";
import type { SaveCommand, SavedCommand } from "@/types";

interface Props {
  serverId: string;
  serverName: string;
}

export function SavedCommandsPanel({ serverId, serverName }: Props) {
  const commandService = useService(CommandService);
  const [commands, setCommands] = useState<SavedCommand[]>([]);
  const [form, setForm] = useState<SaveCommand | null>(null);
  const [running, setRunning] = useState<SavedCommand | null>(null);
  const [deleting, setDeleting] = useState<SavedCommand | null>(null);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(() => commandService.listSavedCommands(serverId).then(setCommands), [serverId]);

  useEffect(() => {
    load().catch((e) => setError(String(e)));
  }, [load]);

  async function run(action: () => Promise<unknown>) {
    setError(null);
    try {
      await action();
      await load();
    } catch (e) {
      setError(String(e));
    }
  }

  const add = () => setForm({ server_id: serverId, name: "", command: "", confirm: false });

  return (
    <div>
      <SectionTitle
        right={
          <Button size="sm" onClick={add}>
            Add command
          </Button>
        }
      >
        Saved commands
      </SectionTitle>
      {error && <Notice kind="error">{error}</Notice>}

      {form && (
        <Card className="p-4 mb-3">
          <form
            className="flex flex-col gap-3"
            onSubmit={(event) => {
              event.preventDefault();
              run(async () => {
                await commandService.saveCommand(form);
                setForm(null);
              });
            }}
          >
            <TextField label="Name" value={form.name} onChange={(name) => setForm({ ...form, name })} placeholder="Free disk space" required />
            <TextField
              label="Command"
              mono
              rows={3}
              value={form.command}
              onChange={(command) => setForm({ ...form, command })}
              placeholder="docker image prune -f"
              hint="Kept as plain text on this computer: do not put a password in it."
              required
            />
            <div className="flex flex-wrap items-center justify-between gap-2">
              <Button
                variant="secondary"
                size="sm"
                active={form.confirm}
                aria-pressed={form.confirm}
                onClick={() => setForm({ ...form, confirm: !form.confirm })}
              >
                Ask before running: {form.confirm ? "on" : "off"}
              </Button>
              <span className="flex gap-2">
                <Button variant="secondary" size="sm" onClick={() => setForm(null)}>
                  Cancel
                </Button>
                <Button type="submit" size="sm">
                  Save
                </Button>
              </span>
            </div>
          </form>
        </Card>
      )}

      {commands.length === 0 && !form && !error && (
        <Card className="p-8 text-center">
          <p className="text-sm text-muted">Save a command you run often. It also shows up in the search.</p>
        </Card>
      )}
      <div className="space-y-2">
        {commands.map((saved) => (
          <Card key={saved.id} className="p-4">
            <div className="flex flex-wrap items-center gap-3">
              <div className="min-w-0 flex-[1_1_12rem]">
                <p className="text-sm font-medium text-ink">{saved.name}</p>
                <p className="truncate font-mono text-xs text-muted" title={saved.command}>
                  {saved.command}
                </p>
              </div>
              <div className="flex gap-1.5">
                <Button size="sm" onClick={() => setRunning(saved)}>
                  Run
                </Button>
                <Button size="sm" variant="secondary" onClick={() => setForm({ ...saved })}>
                  Edit
                </Button>
                <Button size="sm" variant="danger" onClick={() => setDeleting(saved)}>
                  Delete
                </Button>
              </div>
            </div>
          </Card>
        ))}
      </div>

      {running && (
        <RunCommandModal saved={running} serverName={serverName} ask={running.confirm} onClose={() => setRunning(null)} />
      )}
      <ConfirmModal
        open={!!deleting}
        danger
        title={`Delete ${deleting?.name ?? ""}?`}
        message="Only the saved command is removed. Nothing changes on the server."
        confirmText="Delete"
        onConfirm={() => {
          if (deleting) run(() => commandService.deleteSavedCommand(deleting.id));
          setDeleting(null);
        }}
        onCancel={() => setDeleting(null)}
      />
    </div>
  );
}
