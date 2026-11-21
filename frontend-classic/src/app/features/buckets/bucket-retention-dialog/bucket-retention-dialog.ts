// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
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
import { MatFormField, MatLabel } from '@angular/material/form-field';
import { MatInput } from '@angular/material/input';
import { MatOption, MatSelect } from '@angular/material/select';
import { GetBucketRetentionConfigBody } from '../../../api/models/get-bucket-retention-config-body';
import { PutBucketRetentionRequest } from '../../../api/models/put-bucket-retention-request';
import { toApiFailure } from '../../../core/http/api-failure';
import { ErrorBanner } from '../../../shared/error-banner/error-banner';

export interface BucketRetentionDialogData {
  /** The default retention the bucket has now, if any. */
  readonly retention: GetBucketRetentionConfigBody | null;
  readonly save: (retention: PutBucketRetentionRequest) => Promise<void>;
}

/** Edit the default retention that new objects of a bucket with object locking get. Closes with `true` once saved. */
@Component({
  selector: 'app-bucket-retention-dialog',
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
    ReactiveFormsModule,
  ],
  templateUrl: './bucket-retention-dialog.html',
  styleUrl: '../bucket-dialog.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class BucketRetentionDialog {
  private readonly data = inject<BucketRetentionDialogData>(MAT_DIALOG_DATA);
  private readonly ref =
    inject<MatDialogRef<BucketRetentionDialog, boolean>>(MatDialogRef);
  private readonly fb = inject(FormBuilder).nonNullable;
  private readonly current = this.data.retention;

  protected readonly busy = signal(false);
  protected readonly error = signal<string | null>(null);
  protected readonly form = this.fb.group({
    mode: [this.current?.mode ?? 'governance'],
    unit: [this.current?.unit ?? 'days'],
    validity: [
      this.current?.validity ?? 30,
      [Validators.required, Validators.min(1)],
    ],
  });

  protected async submit(): Promise<void> {
    if (this.form.invalid || this.busy()) {
      return;
    }
    this.busy.set(true);
    this.error.set(null);
    try {
      await this.data.save(this.form.getRawValue());
      this.ref.close(true);
    } catch (error) {
      this.error.set(toApiFailure(error).message);
      this.busy.set(false);
    }
  }
}
