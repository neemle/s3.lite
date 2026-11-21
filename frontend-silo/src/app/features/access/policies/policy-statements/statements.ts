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
/** One statement of an IAM policy, normalised for display. */
export interface StatementView {
  readonly effect: string;
  readonly actions: readonly string[];
  readonly resources: readonly string[];
}

function toList(value: unknown): string[] {
  if (typeof value === 'string') {
    return [value];
  }
  return Array.isArray(value)
    ? value.filter((v): v is string => typeof v === 'string')
    : [];
}

function toStatement(raw: unknown): StatementView {
  const item = (raw ?? {}) as Record<string, unknown>;
  const effect = item['Effect'];
  return {
    effect: typeof effect === 'string' ? effect : '',
    actions: toList(item['Action']),
    resources: toList(item['Resource']),
  };
}

/** Statements of a policy document; unparsable or statement-less policies give an empty list. */
export function parseStatements(policy: string | undefined): StatementView[] {
  try {
    const doc = JSON.parse(policy || '{}') as Record<string, unknown>;
    const raw = doc['Statement'];
    const list = Array.isArray(raw) ? raw : raw ? [raw] : [];
    return list.map(toStatement);
  } catch {
    return [];
  }
}

/** Statements with an action, resource or effect containing the term (case-insensitive). */
export function filterStatements(
  statements: readonly StatementView[],
  term: string,
): StatementView[] {
  const needle = term.trim().toLowerCase();
  if (!needle) {
    return [...statements];
  }
  return statements.filter((s) =>
    [s.effect, ...s.actions, ...s.resources].some((text) =>
      text.toLowerCase().includes(needle),
    ),
  );
}
