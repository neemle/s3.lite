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
import {
  ChangeDetectionStrategy,
  Component,
  computed,
  input,
} from '@angular/core';
import { MatIcon } from '@angular/material/icon';
import { MatTooltip } from '@angular/material/tooltip';
import { IdpField, IdpValues } from '../data/idp-fields';

interface ValueRow {
  readonly key: string;
  readonly label: string;
  readonly text: string;
  readonly envName: string | undefined;
}

/** Read-only label/value grid of a configuration; keys set from the environment are marked. */
@Component({
  selector: 'app-idp-value-list',
  imports: [MatIcon, MatTooltip],
  templateUrl: './idp-value-list.html',
  styleUrl: './idp-value-list.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class IdpValueList {
  readonly fields = input.required<readonly IdpField[]>();
  readonly values = input.required<IdpValues>();
  readonly overrides = input<IdpValues>({});

  protected readonly rows = computed<ValueRow[]>(() =>
    this.fields()
      .filter((field) => !field.editOnly)
      .map((field) => ({
        key: field.key,
        label: field.label,
        text: this.text(field),
        envName: this.overrides()[field.key],
      })),
  );

  private text(field: IdpField): string {
    const value = this.values()[field.key] ?? '';
    if (field.type === 'toggle' && value !== '') {
      return value === 'on' ? 'On' : 'Off';
    }
    return value;
  }
}
