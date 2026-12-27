import { useService } from "@/di";
import { SessionService } from "@/services/session.service";
import { Button } from "@/components/Button";
import { InteractiveTerminal } from "@/components/InteractiveTerminal";
import { Modal } from "@/components/infra/Modal";
import type { Instance, Scope } from "@/types";

export interface OpenShell {
  instance: Instance;
  container?: string;
  sessionId: string;
}

interface ShellModalProps {
  scope: Scope;
  shell: OpenShell;
  onChange: (shell: OpenShell) => void;
  onClose: () => void;
}

/** A shell in one instance, with a choice of its containers. */
export function ShellModal({ scope, shell, onChange, onClose }: ShellModalProps) {
  const sessionService = useService(SessionService);

  return (
    <Modal title={`Shell · ${shell.instance.name}`} onClose={onClose} wide>
      {scope.kind === "cluster" && shell.instance.containers.length > 1 && (
        <div className="flex flex-wrap gap-2 mb-3">
          {shell.instance.containers.map(({ name }) => (
            <Button
              key={name}
              size="sm"
              variant="secondary"
              active={name === shell.container}
              onClick={() => onChange({ instance: shell.instance, container: name, sessionId: crypto.randomUUID() })}
            >
              {name}
            </Button>
          ))}
        </div>
      )}
      <InteractiveTerminal
        key={shell.sessionId}
        sessionId={shell.sessionId}
        shell={{
          label: shell.container ? `${shell.instance.name} / ${shell.container}` : shell.instance.name,
          start: (cols, rows) =>
            sessionService.shellStart(scope, shell.sessionId, {
              instance: shell.instance.name,
              namespace: shell.instance.namespace || undefined,
              container: shell.container,
              cols,
              rows,
            }),
        }}
      />
    </Modal>
  );
}
