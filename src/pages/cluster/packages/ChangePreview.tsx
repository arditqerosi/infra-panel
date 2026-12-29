import { useMemo, useState } from "react";
import { Button } from "@/components";
import { DiffLines } from "@/components/infra/DiffLines";
import { Notice, SectionTitle, td, th } from "@/components/infra/bits";
import { changedLines, lineDiff } from "@/lib/lineDiff";
import type { PackageObjectChange, PackagePreview } from "@/types";

const EFFECTS: Record<PackageObjectChange["effect"], { text: string; className: string }> = {
  added: { text: "New", className: "text-fineink" },
  changed: { text: "Changes", className: "text-busyink" },
  removed: { text: "Is deleted", className: "text-badink" },
  same: { text: "Stays the same", className: "text-muted" },
};

function Difference({ before, after }: { before: string; after: string }) {
  const lines = useMemo(() => {
    if (!before || !after) {
      const kind = before ? "removed" : "added";
      return (before || after)
        .trimEnd()
        .split("\n")
        .map((text) => ({ kind, text }) as const);
    }
    return changedLines(lineDiff(before, after));
  }, [before, after]);
  return <DiffLines className="max-h-96" lines={lines} />;
}

function ObjectRow({ change }: { change: PackageObjectChange }) {
  const [open, setOpen] = useState(false);
  const effect = EFFECTS[change.effect];
  const title = `${change.kind} ${change.name}`;
  return (
    <>
      <tr className="border-t border-line">
        <td className={`${td} max-w-lg`}>
          <span className="break-words">{title}</span>
          {change.namespace && <span className="block text-xs text-muted">In {change.namespace}</span>}
          {change.conflict && <span className="block text-xs text-badink break-words">{change.conflict}</span>}
          {change.unchecked && <span className="block text-xs text-warnink break-words">Not checked: {change.unchecked}</span>}
          {change.hidden_change && <span className="block text-xs text-muted">Something hidden changes, such as a password.</span>}
        </td>
        <td className={td}>
          <span className={effect.className}>{effect.text}</span>
        </td>
        <td className={`${td} text-right`}>
          {(change.before || change.after) && change.before !== change.after && (
            <Button
              size="sm"
              variant="secondary"
              aria-expanded={open}
              aria-label={`${open ? "Hide" : "Show"} ${title}`}
              onClick={() => setOpen(!open)}
            >
              {open ? "Hide" : "Show"}
            </Button>
          )}
        </td>
      </tr>
      {open && (
        <tr>
          <td colSpan={3} className="px-3 pb-3 max-w-0">
            <Difference before={change.before} after={change.after} />
          </td>
        </tr>
      )}
    </>
  );
}

/** What must be read before the change, most important first. */
function Warnings({ preview }: { preview: PackagePreview }) {
  const foreign = preview.changes.some((one) => one.foreign);
  const conflicts = preview.changes.some((one) => one.conflict && !one.foreign);
  return (
    <>
      {foreign && (
        <Notice kind="error">
          Something with the same name is there already and does not belong to this package. Helm refuses this. Choose another name or
          namespace, or remove what is there.
        </Notice>
      )}
      {conflicts && (
        <Notice kind="error">
          {
            "Somebody else changed the same fields since the last change, for example with Scale in this app. Helm stops at these. Either put their value into the settings, or let the package overwrite it."
          }
        </Notice>
      )}
      {!conflicts && preview.blocks_going_back.length > 0 && (
        <Notice kind="warning">
          {`If this update fails, Helm cannot go back by itself, because somebody else changed these since:\n${preview.blocks_going_back.join("\n")}\nLet the package overwrite them, and going back works.`}
        </Notice>
      )}
      {preview.large_jump && (
        <Notice kind="warning">
          A large step between versions: its maker does not promise that everything keeps working. Read the notes of the new version first.
        </Notice>
      )}
      {preview.outdated_types.length > 0 && (
        <Notice kind="warning">
          {`This version brings newer object types, and Helm does not update those by itself. The documentation of the package says how:\n${preview.outdated_types.join("\n")}`}
        </Notice>
      )}
      {preview.readable.length > 0 && (
        <Notice kind="warning">
          {`These look like passwords. Helm saves them readable, so everyone who may read the Secrets of the namespace can see them: ${preview.readable.join(", ")}.`}
        </Notice>
      )}
      {preview.overwrites && (
        <Notice kind="warning">Helm 3 made this package. What others changed by hand is overwritten without a further question.</Notice>
      )}
      {preview.not_checked && (
        <Notice kind="warning">
          {`The cluster could not check the package as a whole. This is normal when it brings its own object types. The cluster says:\n${preview.not_checked}`}
        </Notice>
      )}
      {preview.new_types.length > 0 && <Notice>{`Brings new object types for the whole cluster:\n${preview.new_types.join("\n")}`}</Notice>}
      {preview.hooks.length > 0 && <Notice>{`Runs or creates these around the change:\n${preview.hooks.join("\n")}`}</Notice>}
      {preview.creates_namespace && <Notice>The namespace does not exist yet and is created.</Notice>}
    </>
  );
}

export function ChangePreview({ preview }: { preview: PackagePreview }) {
  const settingsChange = preview.revision > 0 && preview.settings_before !== preview.settings_after;
  return (
    <section className="flex flex-col gap-4">
      <div>
        <SectionTitle>What changes</SectionTitle>
        <p className="text-sm text-muted">
          Nothing was changed yet. {preview.same > 0 && `${preview.same} ${preview.same === 1 ? "object stays" : "objects stay"} the same.`}
        </p>
      </div>
      <Warnings preview={preview} />
      {preview.changes.length === 0 ? (
        <p className="text-sm text-muted">No object of the cluster changes.</p>
      ) : (
        <div className="overflow-x-auto">
          <table className="w-full">
            <thead>
              <tr>
                <th className={th}>Object</th>
                <th className={th}>Effect</th>
                <th className={th} />
              </tr>
            </thead>
            <tbody>
              {preview.changes.map((change) => (
                <ObjectRow key={`${change.kind}/${change.namespace}/${change.name}`} change={change} />
              ))}
            </tbody>
          </table>
        </div>
      )}
      {settingsChange && (
        <div>
          <h4 className="mb-2 text-sm font-semibold text-ink">Settings</h4>
          <Difference before={preview.settings_before} after={preview.settings_after} />
        </div>
      )}
    </section>
  );
}
