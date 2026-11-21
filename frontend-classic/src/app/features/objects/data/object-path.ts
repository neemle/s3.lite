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
/** Pure helpers for object keys and prefixes. */

export interface Crumb {
  readonly label: string;
  /** Prefix to navigate to ("" is the bucket root). */
  readonly prefix: string;
}

/** "a/b" -> "a/b/", "/" or undefined -> "" (the bucket root). */
export function normalizePrefix(raw: string | null | undefined): string {
  const trimmed = (raw ?? '').replace(/^\/+/, '');
  if (trimmed === '' || trimmed.endsWith('/')) {
    return trimmed;
  }
  return `${trimmed}/`;
}

export function breadcrumbs(prefix: string): Crumb[] {
  const parts = prefix.split('/').filter((part) => part !== '');
  return parts.map((label, index) => ({
    label,
    prefix: `${parts.slice(0, index + 1).join('/')}/`,
  }));
}

/** The part of a key shown in the table: the key relative to the current prefix. */
export function displayName(key: string, prefix: string): string {
  return key.startsWith(prefix) ? key.slice(prefix.length) : key;
}

/** Policy resource name for permission checks: "bucket" or "bucket/prefix/". */
export function permissionResource(bucket: string, prefix: string): string {
  return prefix === '' ? bucket : `${bucket}/${prefix}`;
}

/** Folder names are single or nested segments without empty parts. */
export function cleanFolderName(raw: string): string {
  return raw
    .split('/')
    .map((part) => part.trim())
    .filter((part) => part !== '')
    .join('/');
}

/**
 * Object key for an uploaded file: current prefix plus the file's relative folder
 * (drag and drop entries or `webkitRelativePath`) plus its name.
 */
export function uploadKey(
  prefix: string,
  relativePath: string,
  fileName: string,
): string {
  const relative = (relativePath || fileName).replace(/^\/+/, '');
  return `${prefix}${relative}`;
}

/** Content-Disposition `filename="..."` as the React console reads it. */
export function filenameFromDisposition(
  header: string | null,
  fallback: string,
): string {
  if (!header) {
    return fallback;
  }
  const decoded = decodeURIComponent(header);
  return decoded.split('"')[1] || fallback;
}

export function lastSegment(key: string): string {
  const parts = key.split('/').filter((part) => part !== '');
  return parts[parts.length - 1] ?? key;
}
