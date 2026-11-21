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
const UNITS = ['B', 'KiB', 'MiB', 'GiB', 'TiB', 'PiB'] as const;
const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

/** 1536 -> "1.5 KiB". */
export function niceBytes(size: number | undefined): string {
  let value = size ?? 0;
  let unit = 0;
  while (value >= 1024 && unit < UNITS.length - 1) {
    value /= 1024;
    unit += 1;
  }
  const digits = unit === 0 || value >= 100 ? 0 : 1;
  return `${value.toFixed(digits)} ${UNITS[unit]}`;
}

function plural(count: number, word: string): string {
  return `${count} ${word}${count === 1 ? '' : 's'}`;
}

/** "3 days ago"; falls back to "Just now" below a minute. */
export function timeAgo(iso: string | undefined, now = Date.now()): string {
  const time = iso ? new Date(iso).getTime() : NaN;
  if (Number.isNaN(time)) {
    return 'N/A';
  }
  const diff = Math.max(0, now - time);
  if (diff >= DAY) {
    return `${plural(Math.floor(diff / DAY), 'day')} ago`;
  }
  if (diff >= HOUR) {
    return `${plural(Math.floor(diff / HOUR), 'hour')} ago`;
  }
  return diff >= MINUTE
    ? `${plural(Math.floor(diff / MINUTE), 'minute')} ago`
    : 'Just now';
}

export function formatDate(iso: string | undefined): string {
  const date = iso ? new Date(iso) : null;
  return date && !Number.isNaN(date.getTime()) ? date.toLocaleString() : 'N/A';
}

export function safeDecode(value: string): string {
  try {
    return decodeURIComponent(value);
  } catch {
    return value;
  }
}

/** Metadata values arrive as strings or string arrays; render both as text. */
export function metadataText(value: unknown): string {
  if (Array.isArray(value)) {
    return value.map((item) => safeDecode(String(item))).join(', ');
  }
  return safeDecode(String(value ?? ''));
}

/** Last path segment of a key: "a/b/c.txt" -> "c.txt". */
export function baseName(key: string): string {
  const parts = key.split('/').filter((part) => part !== '');
  return parts[parts.length - 1] ?? key;
}

/** True when the version id is a real one (not the "null" placeholder of unversioned buckets). */
export function hasRealVersion(versionId: string | undefined): boolean {
  return !!versionId && versionId !== 'null';
}

export function isLegalHoldOn(status: string | undefined): boolean {
  const normalized = (status ?? '').toUpperCase();
  return normalized === 'ON' || normalized === 'ENABLED';
}
