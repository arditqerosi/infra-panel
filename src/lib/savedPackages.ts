import type { SavedPackage } from "@/types";

/** Why a package of a file is left out, or null when it can be installed. */
export function whyNotInstalled(one: SavedPackage): string | null {
  if (one.here !== null) return `Is here already${one.here ? `, version ${one.here}` : ""}. It is not touched.`;
  if (!one.source) return "The file does not say where it came from. Install it by hand.";
  if (one.needs_passwords) return "Its passwords are not in the file. Install it by hand.";
  if (!one.source_listed) return "Its source is not in your list.";
  return null;
}
