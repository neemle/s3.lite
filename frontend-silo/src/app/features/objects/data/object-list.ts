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
import { ObjectRow } from './object-row';

export type SortField = 'name' | 'lastModified' | 'size';
export type SortDirection = 'asc' | 'desc';

export interface SortState {
  readonly field: SortField;
  readonly direction: SortDirection;
}

export interface ListFilter {
  readonly search: string;
  readonly showDeleted: boolean;
}

export function filterRows(
  rows: readonly ObjectRow[],
  filter: ListFilter,
): ObjectRow[] {
  const needle = filter.search.trim().toLowerCase();
  return rows.filter(
    (row) =>
      (filter.showDeleted || !row.deleted) &&
      (needle === '' || row.key.toLowerCase().includes(needle)),
  );
}

function compareField(a: ObjectRow, b: ObjectRow, field: SortField): number {
  if (field === 'size') {
    return a.size - b.size;
  }
  if (field === 'lastModified') {
    return a.lastModified.localeCompare(b.lastModified);
  }
  return a.key.localeCompare(b.key, undefined, {
    numeric: true,
    sensitivity: 'base',
  });
}

/** Folders always come first; ties fall back to the name, then the version listing order. */
export function sortRows(
  rows: readonly ObjectRow[],
  sort: SortState,
): ObjectRow[] {
  const sign = sort.direction === 'asc' ? 1 : -1;
  return [...rows].sort((a, b) => {
    if (a.folder !== b.folder) {
      return a.folder ? -1 : 1;
    }
    return compareField(a, b, sort.field) * sign || compareField(a, b, 'name');
  });
}
