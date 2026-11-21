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
import { FormControl, FormRecord, Validators } from '@angular/forms';
import { IdpField, IdpValues } from './idp-fields';

export type IdpForm = FormRecord<FormControl<string>>;

/**
 * One string control per field. Toggles hold `on` / `off`, or '' while untouched so that
 * a create request only carries the toggles the user actually set.
 */
export function buildIdpForm(
  fields: readonly IdpField[],
  values: IdpValues = {},
): IdpForm {
  const controls: Record<string, FormControl<string>> = {};
  for (const item of fields) {
    controls[item.key] = new FormControl(values[item.key] ?? '', {
      nonNullable: true,
      validators: item.required ? [Validators.required] : [],
    });
  }
  return new FormRecord(controls);
}

/**
 * Space separated `key=value` pairs as the `input` of the IDP endpoints. A key is sent when it
 * has a value or when it had one before (an emptied field clears the key).
 */
export function buildInput(
  fields: readonly IdpField[],
  values: IdpValues,
  original: IdpValues = {},
): string {
  return fields
    .filter(
      (item) =>
        (values[item.key] ?? '') !== '' || (original[item.key] ?? '') !== '',
    )
    .map((item) => `${item.key}=${values[item.key] ?? ''}`)
    .join(' ');
}
