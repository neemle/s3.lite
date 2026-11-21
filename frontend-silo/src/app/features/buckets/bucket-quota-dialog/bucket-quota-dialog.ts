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
import { toSignal } from '@angular/core/rxjs-interop';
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
import { MatFormField, MatLabel } from '@angular/material/form-field';
import { MatInput } from '@angular/material/input';
import { MatOption, MatSelect } from '@angular/material/select';
import { MatSlideToggle } from '@angular/material/slide-toggle';
import { toApiFailure } from '../../../core/http/api-failure';
import { ErrorBanner } from '../../../shared/error-banner/error-banner';
import {
  SIZE_UNITS,
  SizeUnit,
  fromBytes,
  toBytes,
} from '../../../shared/bucket-format';

export interface BucketQuotaDialogData {
  /** Current hard quota in bytes; undefined when none is set. */
  readonly bytes?: number;
  readonly save: (enabled: boolean, bytes: number) => Promise<void>;
}

/** Edit the hard quota of a bucket. Closes with `true` once saved. */
@Component({
  selector: 'app-bucket-quota-dialog',
  imports: [
    ErrorBanner,
    MatButton,
    MatDialogActions,
    MatDialogClose,
    MatDialogContent,
    MatDialogTitle,
    MatFormField,
    MatInput,
    MatLabel,
    MatOption,
    MatSelect,
    MatSlideToggle,
    ReactiveFormsModule,
  ],
  templateUrl: './bucket-quota-dialog.html',
  styleUrl: './bucket-quota-dialog.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class BucketQuotaDialog {
  private readonly data = inject<BucketQuotaDialogData>(MAT_DIALOG_DATA);
  private readonly ref =
    inject<MatDialogRef<BucketQuotaDialog, boolean>>(MatDialogRef);
  private readonly fb = inject(FormBuilder).nonNullable;

  protected readonly units = SIZE_UNITS;
  protected readonly busy = signal(false);
  protected readonly error = signal<string | null>(null);
  protected readonly form = this.fb.group({
    enabled: [this.data.bytes !== undefined && this.data.bytes > 0],
    amount: [this.initial().amount, [Validators.required, Validators.min(1)]],
    unit: [this.initial().unit as SizeUnit],
  });
  protected readonly enabled = toSignal(
    this.form.controls.enabled.valueChanges,
    {
      initialValue: this.form.controls.enabled.value,
    },
  );

  protected async submit(): Promise<void> {
    if (this.form.invalid || this.busy()) {
      return;
    }
    const { enabled, amount, unit } = this.form.getRawValue();
    this.busy.set(true);
    this.error.set(null);
    try {
      await this.data.save(enabled, toBytes(amount, unit));
      this.ref.close(true);
    } catch (error) {
      this.error.set(toApiFailure(error).message);
      this.busy.set(false);
    }
  }

  private initial(): { amount: number; unit: SizeUnit } {
    const bytes = this.data.bytes;
    return bytes ? fromBytes(bytes) : { amount: 1, unit: 'GiB' };
  }
}
