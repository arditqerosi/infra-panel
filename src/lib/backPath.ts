/** Where a wizard returns to. Only a path inside the app counts: the address could come from anywhere. */
export function backPath(wanted: string | null, otherwise: string): string {
  return wanted && /^\/(?![/\\])/.test(wanted) ? wanted : otherwise;
}
