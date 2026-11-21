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
/** Why the text is not a JSON object, or null when it is one. */
export function jsonError(text: string): string | null {
  if (text.trim() === '') {
    return 'The policy cannot be empty.';
  }
  try {
    const parsed: unknown = JSON.parse(text);
    const isObject =
      typeof parsed === 'object' && parsed !== null && !Array.isArray(parsed);
    return isObject ? null : 'The policy must be a JSON object.';
  } catch (failure) {
    return failure instanceof Error ? failure.message : 'Invalid JSON.';
  }
}

/** Re-indents valid JSON with four spaces; any other text is returned untouched. */
export function prettyJson(text: string): string {
  try {
    return JSON.stringify(JSON.parse(text), null, 4);
  } catch {
    return text;
  }
}

export const EMPTY_POLICY = prettyJson(
  '{"Version":"2012-10-17","Statement":[]}',
);
