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
/** Binary size units, smallest first (the React console's `units`). */
export const SIZE_UNITS = ['B', 'KiB', 'MiB', 'GiB', 'TiB', 'PiB'] as const;
export type SizeUnit = (typeof SIZE_UNITS)[number];

/** 1536 -> "1.5 KiB". */
export function formatBytes(bytes: number | undefined): string {
  let value = bytes ?? 0;
  let unit = 0;
  while (value >= 1024 && unit < SIZE_UNITS.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value.toFixed(unit === 0 ? 0 : 1)} ${SIZE_UNITS[unit]}`;
}

/** Amount in the given unit to bytes. */
export function toBytes(amount: number, unit: SizeUnit): number {
  return Math.round(amount * 1024 ** SIZE_UNITS.indexOf(unit));
}

/** Bytes to the largest unit that keeps the amount a whole number (for quota editing). */
export function fromBytes(bytes: number): { amount: number; unit: SizeUnit } {
  let amount = bytes;
  let unit = 0;
  while (
    amount >= 1024 &&
    amount % 1024 === 0 &&
    unit < SIZE_UNITS.length - 1
  ) {
    amount /= 1024;
    unit += 1;
  }
  return { amount, unit: SIZE_UNITS[unit] };
}

/** Share of the quota in use, 0-100; null when there is no quota. */
export function usagePercent(
  size: number | undefined,
  quota: number | undefined,
): number | null {
  if (!quota || quota <= 0) {
    return null;
  }
  return Math.min(100, Math.round(((size ?? 0) / quota) * 100));
}
