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
  input,
  output,
} from '@angular/core';
import {
  MatFormField,
  MatHint,
  MatLabel,
  MatSuffix,
} from '@angular/material/form-field';
import { MatIcon } from '@angular/material/icon';
import { MatInput } from '@angular/material/input';
import { MatSlideToggle } from '@angular/material/slide-toggle';
import { MatTooltip } from '@angular/material/tooltip';
import { EnvOverride } from '../../../api/models/env-override';
import { CsvField } from '../csv-field/csv-field';
import { FieldDef } from '../data/field-defs';

/** One generated form control; fields fixed by an environment variable are read-only. */
@Component({
  selector: 'app-settings-field-editor',
  imports: [
    CsvField,
    MatFormField,
    MatHint,
    MatIcon,
    MatInput,
    MatLabel,
    MatSlideToggle,
    MatSuffix,
    MatTooltip,
  ],
  templateUrl: './field-editor.html',
  styleUrl: './field-editor.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class FieldEditor {
  readonly field = input.required<FieldDef>();
  readonly value = input('');
  readonly override = input<EnvOverride | undefined>(undefined);
  readonly disabled = input(false);
  readonly valueChange = output<string>();

  protected onInput(event: Event): void {
    this.valueChange.emit((event.target as HTMLInputElement).value);
  }

  protected inputType(field: FieldDef): string {
    return field.kind === 'text' ? 'text' : field.kind;
  }
}
