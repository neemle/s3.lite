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
/** Material icon ligature for an object key, by extension (port of the React icon map). */
const ICONS_BY_EXTENSION: ReadonlyArray<readonly [string, readonly string[]]> =
  [
    ['movie', ['mp4', 'mov', 'avi', 'mpeg', 'mpg']],
    ['music_note', ['mp3', 'm4a', 'aac']],
    ['picture_as_pdf', ['pdf']],
    ['slideshow', ['ppt', 'pptx']],
    ['table_chart', ['xls', 'xlsx']],
    ['lock', ['cer', 'crt', 'pem']],
    ['code', ['html', 'xml', 'css', 'py', 'go', 'php', 'cpp', 'h', 'java']],
    ['settings', ['cfg', 'yaml']],
    ['storage', ['sql']],
    ['font_download', ['ttf', 'otf']],
    ['description', ['doc', 'docx', 'txt', 'rtf']],
    ['folder_zip', ['zip', 'rar', 'tar', 'gz']],
    ['menu_book', ['epub', 'mobi', 'azw', 'azw3']],
    ['image', ['jpeg', 'jpg', 'gif', 'tiff', 'png', 'heic', 'dng']],
  ];

export function iconFor(key: string): string {
  if (key.endsWith('/')) {
    return 'folder';
  }
  const extension = key.toLowerCase().split('.').pop() ?? '';
  const match = ICONS_BY_EXTENSION.find(([, extensions]) =>
    extensions.includes(extension),
  );
  return match ? match[0] : 'insert_drive_file';
}
