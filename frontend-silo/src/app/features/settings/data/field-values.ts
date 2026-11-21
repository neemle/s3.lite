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
import { ConfigurationKv } from '../../../api/models/configuration-kv';
import { EnvOverride } from '../../../api/models/env-override';
import { FieldDef } from './field-defs';

export type FieldValues = Readonly<Record<string, string>>;
export type FieldOverrides = Readonly<Record<string, EnvOverride>>;

function storedValue(
  kvs: readonly ConfigurationKv[],
  name: string,
): string | undefined {
  return kvs.find((kv) => kv.key === name)?.value;
}

/** Value shown for a field: the server value, or the field default when the server has none. */
function initialValue(field: FieldDef, stored: string | undefined): string {
  if (field.defaultOn) {
    return !stored || stored === 'on' ? 'on' : 'off';
  }
  if (field.kind === 'switch') {
    return stored === 'on' ? 'on' : 'off';
  }
  return stored ?? '';
}

export function buildValues(
  fields: readonly FieldDef[],
  kvs: readonly ConfigurationKv[],
): FieldValues {
  const entries = fields.map((field): [string, string] => [
    field.name,
    initialValue(field, storedValue(kvs, field.name)),
  ]);
  return Object.fromEntries(entries);
}

/** Keys whose value is fixed by an environment variable (read-only in the form). */
export function buildOverrides(
  fields: readonly FieldDef[],
  kvs: readonly ConfigurationKv[],
): FieldOverrides {
  const entries: [string, EnvOverride][] = [];
  for (const field of fields) {
    const override = kvs.find((kv) => kv.key === field.name)?.env_override;
    if (override) {
      entries.push([field.name, override]);
    }
  }
  return Object.fromEntries(entries);
}

/** Key/values to send: trimmed, empty ones and environment-overridden ones left out. */
export function toPayload(
  fields: readonly FieldDef[],
  values: FieldValues,
  overrides: FieldOverrides,
): ConfigurationKv[] {
  return fields
    .filter((field) => !overrides[field.name])
    .map((field) => ({
      key: field.name,
      value: (values[field.name] ?? '').trim(),
    }))
    .filter((kv) => kv.value !== '');
}

export function hasMissingRequired(
  fields: readonly FieldDef[],
  values: FieldValues,
  overrides: FieldOverrides,
): boolean {
  return fields.some(
    (field) =>
      field.required === true &&
      !overrides[field.name] &&
      (values[field.name] ?? '').trim() === '',
  );
}

export function splitCsv(value: string): string[] {
  return value
    .split(',')
    .map((item) => item.trim())
    .filter((item) => item !== '');
}

export function joinCsv(items: readonly string[]): string {
  return items.join(',');
}
