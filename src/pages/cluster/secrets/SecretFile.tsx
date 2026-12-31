import { useState } from "react";
import { Button, Card } from "@/components";
import { Tag } from "@/components/Tag";
import { Notice, td, th } from "@/components/infra/bits";
import { isFilled, openNames, whyNotWritable } from "@/lib/envFiles";
import { ShownValue } from "@/pages/cluster/secrets/ShownValue";
import type { Cluster, EnvFile, EnvFiles, EnvName } from "@/types";

function StateTag({ name }: { name: EnvName }) {
  if (name.twice) return <Tag tone="bad">there twice</Tag>;
  switch (name.state) {
    case "set":
      return <Tag tone="fine">set</Tag>;
    case "same":
      return <Tag tone="idle">same as the template</Tag>;
    case "missing":
      return <Tag tone="warn">missing</Tag>;
    case "empty":
      return <Tag tone={name.may_be_empty ? "idle" : "warn"}>empty</Tag>;
    case "extra":
      return <Tag tone="idle">only here</Tag>;
    case "extra_empty":
      return <Tag tone="idle">only here, empty</Tag>;
  }
}

interface Props {
  cluster: Cluster;
  all: EnvFiles;
  file: EnvFile;
  onSet: (name: EnvName) => void;
}

/** One env file: its names, their states, and what can be done with each. */
export function SecretFile({ cluster, all, file, onSet }: Props) {
  const open = openNames(file).length;
  const problem = whyNotWritable(file, all);
  const [expanded, setExpanded] = useState(open > 0 || problem !== null);
  const readable = file.kind === "file" && !cluster.read_only;
  const writable = problem === null && !all.folder_missing && !cluster.read_only;

  return (
    <Card className="p-5">
      <div className="flex flex-wrap items-center gap-3">
        <h4 className="min-w-0 break-all font-mono text-sm font-semibold text-ink">{file.name}</h4>
        {file.kind === "none" && <Tag tone="warn">no file yet</Tag>}
        {problem && <Tag tone="bad">not safe to use</Tag>}
        {file.kind === "file" && file.names.length > 0 && (
          <span className="text-xs text-muted">{open > 0 ? `${open} of ${file.names.length} without a value` : `${file.names.length} ${file.names.length === 1 ? "name" : "names"}`}</span>
        )}
        {file.names.length > 0 && (
          <Button size="sm" variant="secondary" className="ml-auto" aria-expanded={expanded} onClick={() => setExpanded(!expanded)}>
            {expanded ? "Close" : "Open"}
          </Button>
        )}
      </div>
      {expanded && (
        <div className="mt-4 flex flex-col gap-3">
          {problem && <Notice kind="error">{problem}</Notice>}
          {file.odd_lines > 0 && (
            <Notice kind="warning">
              {`${file.odd_lines} ${file.odd_lines === 1 ? "line is" : "lines are"} not NAME=value. kubectl refuses such a file, or takes the value from somewhere else.`}
            </Notice>
          )}
          {file.names.length > 0 && (
            <div className="overflow-x-auto">
              <table className="w-full">
                <thead>
                  <tr>
                    <th className={th}>Name</th>
                    <th className={th}>State</th>
                    <th className={th} />
                  </tr>
                </thead>
                <tbody>
                  {file.names.map((name) => (
                    <tr key={name.name} className="border-t border-line">
                      <td className={`${td} min-w-52 break-all font-mono`}>{name.name}</td>
                      <td className={td}>
                        <StateTag name={name} />
                      </td>
                      <td className={td}>
                        {!name.twice && (
                          <div className="flex flex-wrap items-center justify-end gap-2">
                            {readable && isFilled(name) && <ShownValue clusterId={cluster.id} file={file} name={name.name} />}
                            {writable && (
                              <Button size="sm" variant="secondary" onClick={() => onSet(name)}>
                                {isFilled(name) ? "Replace" : "Set"}
                              </Button>
                            )}
                          </div>
                        )}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </div>
      )}
    </Card>
  );
}
