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
  output,
} from '@angular/core';
import { COMMA, ENTER } from '@angular/cdk/keycodes';
import { MatChipsModule, MatChipInputEvent } from '@angular/material/chips';
import { MatFormField, MatHint, MatLabel } from '@angular/material/form-field';
import { MatIcon } from '@angular/material/icon';
import { joinCsv, splitCsv } from '../data/field-values';

/** Comma separated list edited as chips (the React CSV multi selector). */
@Component({
  selector: 'app-settings-csv-field',
  imports: [MatChipsModule, MatFormField, MatHint, MatIcon, MatLabel],
  templateUrl: './csv-field.html',
  styleUrl: './csv-field.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class CsvField {
  readonly label = input.required<string>();
  readonly value = input('');
  readonly hint = input('');
  readonly placeholder = input('');
  readonly disabled = input(false);
  readonly valueChange = output<string>();

  protected readonly separators = [ENTER, COMMA];
  protected readonly items = computed(() => splitCsv(this.value()));

  protected add(event: MatChipInputEvent): void {
    const added = splitCsv(event.value);
    event.chipInput.clear();
    if (added.length === 0) {
      return;
    }
    this.valueChange.emit(joinCsv([...new Set([...this.items(), ...added])]));
  }

  protected remove(item: string): void {
    this.valueChange.emit(joinCsv(this.items().filter((it) => it !== item)));
  }
}
