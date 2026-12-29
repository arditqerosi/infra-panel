/** The step whose log is shown. Until one is chosen: the one that runs, else the one that failed, else the last. */
export function shownStep<T extends { step_id: string; status: string }>(steps: T[], chosen: string | null): T | undefined {
  return (
    steps.find((s) => s.step_id === chosen) ??
    steps.find((s) => s.status === "running") ??
    steps.find((s) => s.status === "failed") ??
    steps[steps.length - 1]
  );
}
