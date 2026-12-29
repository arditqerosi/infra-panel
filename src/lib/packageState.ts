import type { HelmRelease } from "@/types";

export interface PackageState {
  text: string;
  level: "fine" | "warn" | "bad" | "idle";
  /** What to do about it. */
  help?: string;
  command?: string;
}

const RUNS =
  "Helm may still be working on it. When this does not change in a few minutes, Helm was interrupted, and refuses other changes until this is done:";

/** Helm's word for the state of a version, for people. */
export function packageState({ state, revision, name, namespace }: HelmRelease): PackageState {
  const goBack = `helm rollback ${name} --namespace ${namespace}`;
  const remove = `helm uninstall ${name} --namespace ${namespace}`;
  switch (state) {
    case "deployed":
      return { text: "Installed", level: "fine" };
    case "failed":
      return { text: revision === 1 ? "Install failed" : "Last change failed", level: "bad" };
    case "superseded":
      return { text: "Replaced", level: "idle" };
    case "pending-install":
      return { text: "Install not finished", level: "warn", help: RUNS, command: remove };
    case "pending-upgrade":
      return { text: "Update not finished", level: "warn", help: RUNS, command: goBack };
    case "pending-rollback":
      return { text: "Going back not finished", level: "warn", help: RUNS, command: goBack };
    case "uninstalling":
      return { text: "Removal not finished", level: "warn", help: RUNS, command: remove };
    case "uninstalled":
      return { text: "Removed", level: "idle" };
    default:
      return { text: state, level: "warn" };
  }
}

/** One sentence about all packages, or null when there is nothing to do. */
export function packageTrouble(packages: HelmRelease[]): string | null {
  const count = (level: PackageState["level"]) => packages.filter((one) => packageState(one).level === level).length;
  const failed = count("bad");
  const open = count("warn");
  const parts = [
    failed && `${failed} ${failed === 1 ? "package" : "packages"} failed at the last change`,
    open && `${open} ${open === 1 ? "is" : "are"} not finished`,
  ].filter(Boolean);
  return parts.length > 0 ? `${parts.join(", and ")}.` : null;
}

/** A version that worked, is not the newest, and belongs to a package that is not being removed. */
export function canGoBackTo(version: HelmRelease, newest: HelmRelease): boolean {
  const worked = version.state === "superseded" || version.state === "deployed";
  return worked && version.revision !== newest.revision && !newest.state.startsWith("uninstall");
}
