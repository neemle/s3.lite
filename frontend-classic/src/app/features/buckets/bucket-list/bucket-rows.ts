// This file is part of MinIO Console Server
// Copyright (c) 2023 MinIO, Inc.
//
// This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later version.
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the implied warranty
// of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU Affero General Public License for more details.
// You should have received a copy of the GNU Affero General Public License along with this program. If not, see
// <http://www.gnu.org/licenses/>.
//
// Modified (AGPL-3.0 section 5(a)): ported from React to Angular and adapted to the s3.lite server by the s3.lite authors,
// last changed 2026-11-21.
// SPDX-License-Identifier: AGPL-3.0-or-later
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
