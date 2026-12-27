import { useEffect, useState } from "react";
import { useService } from "@/di";
import { CiService } from "@/services/ci.service";
import { CiBadge } from "@/components/ci/CiBadge";
import type { CiState } from "@/types";

const WHILE_IT_RUNS = 30_000;

/** The CI of a project's latest commit. A running one is asked again. */
export function CommitCi({ projectId, commit }: { projectId: string; commit: string }) {
  const ciService = useService(CiService);
  const [state, setState] = useState<CiState | undefined>();
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let gone = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    function look() {
      ciService
        .ciStates(projectId, [commit])
        .then((states) => {
          if (gone) return;
          setState(states[commit]);
          setError(null);
          if (states[commit] === "running") timer = setTimeout(look, WHILE_IT_RUNS);
        })
        .catch((e) => {
          if (!gone) setError(String(e));
        });
    }
    look();
    return () => {
      gone = true;
      clearTimeout(timer);
    };
  }, [projectId, commit]);

  if (error) return <span title={error}>CI not known</span>;
  return <CiBadge state={state} />;
}
