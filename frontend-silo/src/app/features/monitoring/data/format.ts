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
const BYTE_UNITS = ['B', 'KiB', 'MiB', 'GiB', 'TiB', 'PiB'] as const;
const COMPACT = [
  { limit: 1e9, suffix: 'G' },
  { limit: 1e6, suffix: 'M' },
  { limit: 1e3, suffix: 'K' },
] as const;

/** How a metric value is shown. */
export type UnitKind = 'number' | 'bytes' | 'seconds' | 'nanoseconds';

/** 1536 -> "1.5 KiB". */
export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) {
    return '0 B';
  }
  const last = BYTE_UNITS.length - 1;
  const exponent = Math.min(Math.floor(Math.log(bytes) / Math.log(1024)), last);
  const value = bytes / 1024 ** exponent;
  return `${exponent === 0 ? value : value.toFixed(1)} ${BYTE_UNITS[exponent]}`;
}

/** 1250000 -> "1.3M"; small values keep up to two decimals. */
export function formatNumber(value: number): string {
  if (!Number.isFinite(value)) {
    return 'N/A';
  }
  const abs = Math.abs(value);
  const step = COMPACT.find((c) => abs >= c.limit);
  if (step) {
    return `${(value / step.limit).toFixed(1)}${step.suffix}`;
  }
  return String(Math.round(value * 100) / 100);
}

/** 93784 -> "1d 2h"; the two largest non-zero units. */
export function formatDuration(totalSeconds: number): string {
  if (!Number.isFinite(totalSeconds) || totalSeconds < 0) {
    return 'N/A';
  }
  const seconds = Math.floor(totalSeconds);
  const parts: [number, string][] = [
    [Math.floor(seconds / 86400), 'd'],
    [Math.floor((seconds % 86400) / 3600), 'h'],
    [Math.floor((seconds % 3600) / 60), 'm'],
    [seconds % 60, 's'],
  ];
  const shown = parts.filter(([n]) => n > 0).slice(0, 2);
  return shown.length === 0 ? '0s' : shown.map(([n, u]) => n + u).join(' ');
}

export function formatUnit(value: number, unit: UnitKind): string {
  switch (unit) {
    case 'bytes':
      return formatBytes(value);
    case 'seconds':
      return formatDuration(value);
    case 'nanoseconds':
      return formatDuration(value / 1e9);
    default:
      return formatNumber(value);
  }
}

function two(value: number): string {
  return String(value).padStart(2, '0');
}

/** Epoch seconds -> local "HH:mm". */
export function formatClock(epochSeconds: number): string {
  const date = new Date(epochSeconds * 1000);
  return `${two(date.getHours())}:${two(date.getMinutes())}`;
}

/** Epoch seconds -> local "YYYY-MM-DD HH:mm:ss". */
export function formatDateTime(epochSeconds: number): string {
  const d = new Date(epochSeconds * 1000);
  const day = `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())}`;
  return `${day} ${two(d.getHours())}:${two(d.getMinutes())}:${two(d.getSeconds())}`;
}

/** Value formatter of a unit, for chart axes and read-outs. */
export function formatterFor(unit: UnitKind): (value: number) => string {
  return (value) => formatUnit(value, unit);
}
