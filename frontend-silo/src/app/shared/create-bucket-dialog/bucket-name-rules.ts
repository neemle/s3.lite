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
import { AbstractControl, ValidationErrors, ValidatorFn } from '@angular/forms';

export interface NameRule {
  readonly id: string;
  readonly label: string;
  readonly passes: (name: string) => boolean;
}

const IPV4 = /^\d{1,3}(\.\d{1,3}){3}$/;

/** S3 bucket naming rules (the React console's BucketNamingRules checklist). */
export const NAME_RULES: readonly NameRule[] = [
  {
    id: 'length',
    label: 'Between 3 and 63 characters long',
    passes: (n) => n.length >= 3 && n.length <= 63,
  },
  {
    id: 'charset',
    label: 'Only lowercase letters, numbers, dots and hyphens',
    passes: (n) => /^[a-z0-9.-]*$/.test(n),
  },
  {
    id: 'edges',
    label: 'Starts and ends with a letter or number',
    passes: (n) => /^[a-z0-9]/.test(n) && /[a-z0-9]$/.test(n),
  },
  {
    id: 'dots',
    label: 'No two adjacent dots, no dot next to a hyphen',
    passes: (n) => !/\.\.|\.-|-\./.test(n),
  },
  {
    id: 'ip',
    label: 'Not formatted as an IP address',
    passes: (n) => !IPV4.test(n),
  },
];

/** Rules the name breaks (empty name breaks none, `required` covers it). */
export function brokenRules(name: string): NameRule[] {
  return name === '' ? [] : NAME_RULES.filter((rule) => !rule.passes(name));
}

export function bucketNameValidator(
  taken: () => readonly string[],
): ValidatorFn {
  return (control: AbstractControl<string>): ValidationErrors | null => {
    const value = control.value ?? '';
    if (brokenRules(value).length > 0) {
      return { naming: true };
    }
    return taken().includes(value) ? { taken: true } : null;
  };
}
