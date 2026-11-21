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
