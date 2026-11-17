export interface TagRow {
  readonly key: string;
  readonly value: string;
}

export const MAX_TAGS = 10;
const MAX_KEY = 128;
const MAX_VALUE = 256;

export function toRows(
  tags: Readonly<Record<string, string>> | undefined,
): TagRow[] {
  return Object.entries(tags ?? {}).map(([key, value]) => ({ key, value }));
}

export function toTagMap(rows: readonly TagRow[]): Record<string, string> {
  return Object.fromEntries(rows.map((row) => [row.key.trim(), row.value]));
}

/** First problem found in the tag list, or '' when it can be saved. */
export function tagsError(rows: readonly TagRow[]): string {
  const keys = rows.map((row) => row.key.trim());
  if (rows.length > MAX_TAGS) {
    return `An object can have at most ${MAX_TAGS} tags.`;
  }
  if (keys.some((key) => key === '')) {
    return 'Every tag needs a key.';
  }
  if (new Set(keys).size !== keys.length) {
    return 'Tag keys must be unique.';
  }
  if (
    keys.some((key) => key.length > MAX_KEY) ||
    rows.some((row) => row.value.length > MAX_VALUE)
  ) {
    return `Keys are limited to ${MAX_KEY} characters and values to ${MAX_VALUE}.`;
  }
  return '';
}
