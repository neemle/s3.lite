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
  model,
} from '@angular/core';
import { MatButton } from '@angular/material/button';
import { MatFormField, MatLabel } from '@angular/material/form-field';
import { MatInput } from '@angular/material/input';
import { jsonError, prettyJson } from '../json-text';

/**
 * Lightweight JSON policy editor: a monospace textarea with live validation and a
 * "Format" action (the React console used CodeMirror; no editor dependency here).
 */
@Component({
  selector: 'app-access-json-editor',
  imports: [MatButton, MatFormField, MatInput, MatLabel],
  templateUrl: './json-editor.html',
  styleUrl: './json-editor.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class JsonEditor {
  readonly label = input('Policy (JSON)');
  readonly rows = input(14);
  readonly readonly = input(false);
  readonly value = model('');

  protected readonly error = computed(() => jsonError(this.value()));

  protected update(event: Event): void {
    this.value.set((event.target as HTMLTextAreaElement).value);
  }

  protected format(): void {
    this.value.update(prettyJson);
  }
}
