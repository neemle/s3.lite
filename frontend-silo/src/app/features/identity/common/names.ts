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
