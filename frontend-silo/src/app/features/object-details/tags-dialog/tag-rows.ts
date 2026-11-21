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
