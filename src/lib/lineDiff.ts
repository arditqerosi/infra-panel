export interface DiffLine {
  kind: "same" | "added" | "removed";
  text: string;
}

/** The table of a diff has a cell for each pair of lines: about 100 MB with this many. */
const MAX_CELLS = 25_000_000;

/** A line diff (longest common subsequence) of what is between the equal start and end. */
export function lineDiff(before: string, after: string): DiffLine[] {
  const a = before.split("\n");
  const b = after.split("\n");
  const shortest = Math.min(a.length, b.length);
  let start = 0;
  while (start < shortest && a[start] === b[start]) start++;
  let end = 0;
  while (end < shortest - start && a[a.length - 1 - end] === b[b.length - 1 - end]) end++;
  const as = (kind: DiffLine["kind"], lines: string[]) => lines.map((text) => ({ kind, text }));
  const [oldPart, newPart] = [a.slice(start, a.length - end), b.slice(start, b.length - end)];
  const middle =
    oldPart.length * newPart.length > MAX_CELLS
      ? [...as("removed", oldPart), ...as("added", newPart)]
      : longestCommon(oldPart, newPart);
  return [...as("same", a.slice(0, start)), ...middle, ...as("same", a.slice(a.length - end))];
}

function longestCommon(a: string[], b: string[]): DiffLine[] {
  // lengths[i][j]: the longest common subsequence of a[i..] and b[j..].
  const lengths = Array.from({ length: a.length + 1 }, () => new Uint32Array(b.length + 1));
  for (let i = a.length - 1; i >= 0; i--) {
    for (let j = b.length - 1; j >= 0; j--) {
      lengths[i][j] = a[i] === b[j] ? lengths[i + 1][j + 1] + 1 : Math.max(lengths[i + 1][j], lengths[i][j + 1]);
    }
  }
  const lines: DiffLine[] = [];
  let i = 0;
  let j = 0;
  while (i < a.length || j < b.length) {
    if (i < a.length && j < b.length && a[i] === b[j]) {
      lines.push({ kind: "same", text: a[i] });
      i++;
      j++;
    } else if (j >= b.length || (i < a.length && lengths[i + 1][j] >= lengths[i][j + 1])) {
      lines.push({ kind: "removed", text: a[i++] });
    } else {
      lines.push({ kind: "added", text: b[j++] });
    }
  }
  return lines;
}

/** Only the changes, each with `context` unchanged lines around it. `null` marks a gap. */
export function changedLines(lines: DiffLine[], context = 3): (DiffLine | null)[] {
  const keep = lines.map((_, index) =>
    lines.slice(Math.max(0, index - context), index + context + 1).some((line) => line.kind !== "same"),
  );
  const shown: (DiffLine | null)[] = [];
  lines.forEach((line, index) => {
    if (keep[index]) shown.push(line);
    else if (index > 0 && keep[index - 1]) shown.push(null);
  });
  return shown;
}
