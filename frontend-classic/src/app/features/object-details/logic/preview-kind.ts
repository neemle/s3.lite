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
import { PreviewKind } from '../object-details.types';

const BY_EXTENSION: Readonly<
  Record<Exclude<PreviewKind, 'none'>, readonly string[]>
> = {
  image: [
    'jif',
    'jfif',
    'apng',
    'avif',
    'svg',
    'webp',
    'bmp',
    'ico',
    'jpg',
    'jpe',
    'jpeg',
    'gif',
    'png',
  ],
  pdf: ['pdf'],
  audio: ['wav', 'mp3', 'alac', 'aiff', 'dsd', 'pcm'],
  video: ['mp4', 'avi', 'mpg', 'webm', 'mov', 'flv', 'mkv', 'wmv'],
  text: [
    'txt',
    'md',
    'json',
    'yaml',
    'yml',
    'xml',
    'csv',
    'log',
    'ini',
    'toml',
    'sql',
    'sh',
  ],
};

const BY_CONTENT_TYPE: readonly (readonly [string, PreviewKind])[] = [
  ['image', 'image'],
  ['pdf', 'pdf'],
  ['audio', 'audio'],
  ['video', 'video'],
  ['text/', 'text'],
  ['json', 'text'],
  ['xml', 'text'],
];

export function kindFromExtension(name: string): PreviewKind {
  const extension = name.includes('.')
    ? (name.split('.').pop() ?? '').toLowerCase()
    : '';
  const entry = Object.entries(BY_EXTENSION).find(([, list]) =>
    list.includes(extension),
  );
  return (entry?.[0] as PreviewKind | undefined) ?? 'none';
}

export function kindFromContentType(
  contentType: string | undefined,
): PreviewKind {
  const lower = (contentType ?? '').toLowerCase();
  return (
    BY_CONTENT_TYPE.find(([needle]) => lower.includes(needle))?.[1] ?? 'none'
  );
}

/** The extension wins when both agree or the content type is unknown (same rule as the React console). */
export function previewKind(
  name: string,
  contentType: string | undefined,
): PreviewKind {
  const byName = kindFromExtension(name);
  return byName !== 'none' ? byName : kindFromContentType(contentType);
}
