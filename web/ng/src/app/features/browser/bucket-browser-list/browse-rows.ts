import { Bucket } from '../../../api/models/bucket';

export type BrowseView = 'cards' | 'list';

/** Buckets whose name contains the term (the React console filters with `indexOf`). */
export function filterBrowsable(
  buckets: readonly Bucket[],
  term: string,
): readonly Bucket[] {
  const needle = term.trim();
  return needle === ''
    ? buckets
    : buckets.filter((bucket) => bucket.name.includes(needle));
}

/** "R", "W" or "R/W" from the bucket's read/write flags; "-" when neither is known. */
export function accessLabel(bucket: Bucket): string {
  const access = [
    bucket.rw_access?.read ? 'R' : '',
    bucket.rw_access?.write ? 'W' : '',
  ].filter(Boolean);
  return access.length > 0 ? access.join('/') : '-';
}
