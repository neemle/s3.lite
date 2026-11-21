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
  inject,
  signal,
} from '@angular/core';
import { FormBuilder, ReactiveFormsModule, Validators } from '@angular/forms';
import { MatButton } from '@angular/material/button';
import {
  MAT_DIALOG_DATA,
  MatDialogActions,
  MatDialogClose,
  MatDialogContent,
  MatDialogRef,
  MatDialogTitle,
} from '@angular/material/dialog';
import { MatFormField, MatHint, MatLabel } from '@angular/material/form-field';
import { MatInput } from '@angular/material/input';
import { MatOption, MatSelect } from '@angular/material/select';
import { toApiFailure } from '../../../core/http/api-failure';
import { ErrorBanner } from '../../../shared/error-banner/error-banner';

export interface AccessRuleDialogData {
  readonly save: (prefix: string, access: string) => Promise<void>;
}

/** Anonymous access levels of a prefix rule (values as the API expects them). */
export const RULE_ACCESS: readonly { value: string; label: string }[] = [
  { value: 'readonly', label: 'Read only' },
  { value: 'writeonly', label: 'Write only' },
  { value: 'readwrite', label: 'Read and write' },
];

/** Add an anonymous access rule for a prefix. Closes with `true` once saved. */
@Component({
  selector: 'app-access-rule-dialog',
  imports: [
    ErrorBanner,
    MatButton,
    MatDialogActions,
    MatDialogClose,
    MatDialogContent,
    MatDialogTitle,
    MatFormField,
    MatHint,
    MatInput,
    MatLabel,
    MatOption,
    MatSelect,
    ReactiveFormsModule,
  ],
  templateUrl: './access-rule-dialog.html',
  styleUrl: './access-rule-dialog.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class AccessRuleDialog {
  private readonly data = inject<AccessRuleDialogData>(MAT_DIALOG_DATA);
  private readonly ref =
    inject<MatDialogRef<AccessRuleDialog, boolean>>(MatDialogRef);
  private readonly fb = inject(FormBuilder).nonNullable;

  protected readonly levels = RULE_ACCESS;
  protected readonly busy = signal(false);
  protected readonly error = signal<string | null>(null);
  protected readonly form = this.fb.group({
    prefix: ['', [Validators.required]],
    access: ['readonly', [Validators.required]],
  });

  protected async submit(): Promise<void> {
    if (this.form.invalid || this.busy()) {
      return;
    }
    const { prefix, access } = this.form.getRawValue();
    this.busy.set(true);
    this.error.set(null);
    try {
      await this.data.save(prefix.trim(), access);
      this.ref.close(true);
    } catch (error) {
      this.error.set(toApiFailure(error).message);
      this.busy.set(false);
    }
  }
}
