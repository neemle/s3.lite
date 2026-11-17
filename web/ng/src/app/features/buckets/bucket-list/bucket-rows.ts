import { Sort } from '@angular/material/sort';
import { Bucket } from '../../../api/models/bucket';
import { usagePercent } from '../../../shared/bucket-format';

export type BucketColumn =
  'name' | 'access' | 'objects' | 'usage' | 'quota' | 'actions';

/** Case-insensitive name match. */
export function filterBuckets(
  buckets: readonly Bucket[],
  term: string,
): Bucket[] {
  const needle = term.trim().toLowerCase();
  return buckets.filter((b) => b.name.toLowerCase().includes(needle));
}

function sortValue(bucket: Bucket, column: string): string | number {
  switch (column) {
    case 'access':
      return bucket.access ?? '';
    case 'objects':
      return bucket.objects ?? 0;
    case 'usage':
      return bucket.size ?? 0;
    case 'quota':
      return usagePercent(bucket.size, bucket.details?.quota?.quota) ?? -1;
    default:
      return bucket.name.toLowerCase();
  }
}

function compare(a: string | number, b: string | number): number {
  if (typeof a === 'number' && typeof b === 'number') {
    return a - b;
  }
  return String(a).localeCompare(String(b));
}

/** Sorts a copy; no direction means list order. */
export function sortBuckets(buckets: readonly Bucket[], sort: Sort): Bucket[] {
  const copy = [...buckets];
  if (!sort.direction) {
    return copy;
  }
  const sign = sort.direction === 'asc' ? 1 : -1;
  return copy.sort(
    (a, b) =>
      sign * compare(sortValue(a, sort.active), sortValue(b, sort.active)),
  );
}
