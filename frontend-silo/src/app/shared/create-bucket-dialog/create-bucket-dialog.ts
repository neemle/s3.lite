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
  DestroyRef,
  inject,
  signal,
} from '@angular/core';
import { takeUntilDestroyed, toSignal } from '@angular/core/rxjs-interop';
import { FormBuilder, ReactiveFormsModule, Validators } from '@angular/forms';
import { MatButton } from '@angular/material/button';
import {
  MatDialogActions,
  MatDialogClose,
  MatDialogContent,
  MatDialogRef,
  MatDialogTitle,
} from '@angular/material/dialog';
import { MatError, MatFormField, MatLabel } from '@angular/material/form-field';
import { MatIcon } from '@angular/material/icon';
import { MatInput } from '@angular/material/input';
import { MatOption, MatSelect } from '@angular/material/select';
import { MatSlideToggle } from '@angular/material/slide-toggle';
import { ObjectRetentionMode } from '../../api/models/object-retention-mode';
import { ObjectRetentionUnit } from '../../api/models/object-retention-unit';
import { toApiFailure } from '../../core/http/api-failure';
import { ErrorBanner } from '../error-banner/error-banner';
import { SIZE_UNITS, SizeUnit } from '../bucket-format';
import {
  NAME_RULES,
  bucketNameValidator,
  brokenRules,
} from './bucket-name-rules';
import { BucketListStore } from '../bucket-list-store';
import { toMakeBucketRequest } from './create-bucket-request';

/** Create-bucket form; closes with the new bucket name. */
@Component({
  selector: 'app-create-bucket-dialog',
  imports: [
    ErrorBanner,
    MatButton,
    MatDialogActions,
    MatDialogClose,
    MatDialogContent,
    MatDialogTitle,
    MatError,
    MatFormField,
    MatIcon,
    MatInput,
    MatLabel,
    MatOption,
    MatSelect,
    MatSlideToggle,
    ReactiveFormsModule,
  ],
  templateUrl: './create-bucket-dialog.html',
  styleUrl: './create-bucket-dialog.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class CreateBucketDialog {
  private readonly store = inject(BucketListStore);
  private readonly ref =
    inject<MatDialogRef<CreateBucketDialog, string>>(MatDialogRef);
  private readonly destroyRef = inject(DestroyRef);
  private readonly fb = inject(FormBuilder).nonNullable;

  protected readonly units = SIZE_UNITS;
  protected readonly modes: readonly ObjectRetentionMode[] = [
    'governance',
    'compliance',
  ];
  protected readonly retentionUnits: readonly ObjectRetentionUnit[] = [
    'days',
    'years',
  ];
  protected readonly rules = NAME_RULES;
  protected readonly busy = signal(false);
  protected readonly error = signal<string | null>(null);

  protected readonly form = this.fb.group({
    name: [
      '',
      [Validators.required, bucketNameValidator(() => this.store.names())],
    ],
    versioning: [false],
    locking: [false],
    quotaEnabled: [false],
    quotaAmount: [1, [Validators.required, Validators.min(1)]],
    quotaUnit: ['GiB' as SizeUnit],
    retentionEnabled: [false],
    retentionMode: ['governance' as ObjectRetentionMode],
    retentionUnit: ['days' as ObjectRetentionUnit],
    retentionValidity: [1, [Validators.required, Validators.min(1)]],
  });

  protected readonly name = toSignal(this.form.controls.name.valueChanges, {
    initialValue: '',
  });
  protected readonly locking = toSignal(
    this.form.controls.locking.valueChanges,
    {
      initialValue: false,
    },
  );
  protected readonly quotaEnabled = toSignal(
    this.form.controls.quotaEnabled.valueChanges,
    {
      initialValue: false,
    },
  );
  protected readonly retentionEnabled = toSignal(
    this.form.controls.retentionEnabled.valueChanges,
    { initialValue: false },
  );

  constructor() {
    this.form.controls.locking.valueChanges
      .pipe(takeUntilDestroyed(this.destroyRef))
      .subscribe((locking) => this.followLocking(locking));
  }

  protected broken(id: string): boolean {
    const rule = NAME_RULES.find((r) => r.id === id);
    return !!rule && brokenRules(this.name()).includes(rule);
  }

  protected taken(): boolean {
    return this.form.controls.name.hasError('taken');
  }

  protected async submit(): Promise<void> {
    if (this.form.invalid || this.busy()) {
      this.form.markAllAsTouched();
      return;
    }
    this.busy.set(true);
    this.error.set(null);
    const request = toMakeBucketRequest(this.form.getRawValue());
    try {
      await this.store.create(request);
      this.ref.close(request.name);
    } catch (error) {
      this.error.set(toApiFailure(error).message);
      this.busy.set(false);
    }
  }

  /** Object locking needs versioning: force it on and lock the toggle while locking is on. */
  private followLocking(locking: boolean): void {
    const versioning = this.form.controls.versioning;
    if (locking) {
      versioning.setValue(true);
      versioning.disable();
    } else {
      versioning.enable();
    }
  }
}
