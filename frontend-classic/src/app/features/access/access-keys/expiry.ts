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
const NO_EXPIRY_YEAR = 1971;

/** The server reports "no expiry" as the Unix epoch (or nothing at all). */
function parse(iso: string | undefined): Date | null {
  if (!iso) {
    return null;
  }
  const date = new Date(iso);
  const valid = !Number.isNaN(date.getTime());
  return valid && date.getUTCFullYear() >= NO_EXPIRY_YEAR ? date : null;
}

function two(value: number): string {
  return String(value).padStart(2, '0');
}

/** Table text for an expiry: UTC timestamp or "No expiry". */
export function formatExpiry(iso: string | undefined): string {
  const date = parse(iso);
  if (!date) {
    return 'No expiry';
  }
  const day = `${date.getUTCFullYear()}-${two(date.getUTCMonth() + 1)}-${two(date.getUTCDate())}`;
  return `${day} ${two(date.getUTCHours())}:${two(date.getUTCMinutes())} UTC`;
}

/** Value for `<input type="datetime-local">` (local time, minutes) or '' for no expiry. */
export function toLocalInput(iso: string | undefined): string {
  const date = parse(iso);
  if (!date) {
    return '';
  }
  const day = `${date.getFullYear()}-${two(date.getMonth() + 1)}-${two(date.getDate())}`;
  return `${day}T${two(date.getHours())}:${two(date.getMinutes())}`;
}

/** ISO instant for a `datetime-local` value, or undefined when it is empty or invalid. */
export function fromLocalInput(value: string): string | undefined {
  if (!value) {
    return undefined;
  }
  const date = new Date(value);
  return Number.isNaN(date.getTime()) ? undefined : date.toISOString();
}
