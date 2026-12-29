const TAKES_SECRET = /(existingsecret|existingsecretname|passwordsecret)$/i;
const MAX_PLACES = 6;

/**
 * Settings of a chart that take the name of a Secret, such as `auth.existingSecret`.
 * It goes by the indentation of the chart's own values.yaml, and leaves out what is a comment.
 */
export function secretPlaces(defaults: string): string[] {
  const path: { indent: number; name: string }[] = [];
  const found: string[] = [];
  for (const line of defaults.split("\n")) {
    const match = /^( *)([A-Za-z0-9_.-]+):(\s|$)/.exec(line);
    if (!match) continue;
    const indent = match[1].length;
    while (path.length > 0 && path[path.length - 1].indent >= indent) path.pop();
    path.push({ indent, name: match[2] });
    if (TAKES_SECRET.test(match[2])) found.push(path.map((part) => part.name).join("."));
  }
  return found.slice(0, MAX_PLACES);
}

/** `a.b` with a value, as YAML. */
export function asYaml(place: string, value: string): string {
  return place
    .split(".")
    .map((name, depth, all) => `${"  ".repeat(depth)}${name}:${depth === all.length - 1 ? ` ${value}` : ""}`)
    .join("\n");
}
