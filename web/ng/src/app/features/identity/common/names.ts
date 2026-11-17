/** Case-insensitive, locale-aware ascending sort that leaves the input untouched. */
export function sortNames(names: readonly string[]): string[] {
  return [...names].sort((a, b) => a.localeCompare(b));
}

/** Names that contain the term (case-insensitive); an empty term keeps everything. */
export function filterNames(
  names: readonly string[],
  term: string,
): readonly string[] {
  const needle = term.trim().toLowerCase();
  return needle ? names.filter((n) => n.toLowerCase().includes(needle)) : names;
}

/** Splits the comma separated policy string of a group; blank means no policy. */
export function splitPolicies(policy: string | undefined): readonly string[] {
  return (policy ?? '')
    .split(',')
    .map((p) => p.trim())
    .filter((p) => p !== '');
}

/** "1 user" / "3 users". */
export function plural(count: number, noun: string): string {
  return `${count} ${noun}${count === 1 ? '' : 's'}`;
}
