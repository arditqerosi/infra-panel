import type { OutageItem, OutageReport, Weakness } from "@/types";

export const open = ({ items }: Weakness): OutageItem[] => items.filter(({ aside }) => aside === null);

/** How many things stop or lose data when one server dies, without what was put aside. */
export function serious({ weaknesses }: OutageReport): number {
  return weaknesses.filter(({ danger }) => danger !== "weaker").reduce((sum, weakness) => sum + open(weakness).length, 0);
}

export function seriousText(report: OutageReport): string {
  if (report.only_server) return `${report.only_server} is the only server. If it dies, everything stops.`;
  const number = serious(report);
  if (number === 0) return "Nothing known that would stop for long.";
  return number === 1 ? "1 thing would stop or lose data." : `${number} things would stop or lose data.`;
}
