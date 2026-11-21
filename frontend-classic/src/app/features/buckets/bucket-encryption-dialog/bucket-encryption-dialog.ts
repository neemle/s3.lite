// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import {
  ChangeDetectionStrategy,
  Component,
  inject,
  signal,
} from '@angular/core';
import { toSignal } from '@angular/core/rxjs-interop';
import { FormBuilder, ReactiveFormsModule } from '@angular/forms';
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
import { MatSlideToggle } from '@angular/material/slide-toggle';
import { BucketEncryptionInfo } from '../../../api/models/bucket-encryption-info';
import { BucketEncryptionRequest } from '../../../api/models/bucket-encryption-request';
import { toApiFailure } from '../../../core/http/api-failure';
import { ErrorBanner } from '../../../shared/error-banner/error-banner';

export interface BucketEncryptionDialogData {
  /** The default encryption the bucket has now, if any. */
  readonly encryption: BucketEncryptionInfo | null;
  /** Turns the encryption on with this setting, or off when it is null. */
  readonly save: (request: BucketEncryptionRequest | null) => Promise<void>;
}

/** Turn the default encryption of a bucket on or off. Closes with `true` once saved. */
@Component({
  selector: 'app-bucket-encryption-dialog',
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
    MatSlideToggle,
    ReactiveFormsModule,
  ],
  templateUrl: './bucket-encryption-dialog.html',
  styleUrl: '../bucket-dialog.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class BucketEncryptionDialog {
  private readonly data = inject<BucketEncryptionDialogData>(MAT_DIALOG_DATA);
  private readonly ref =
    inject<MatDialogRef<BucketEncryptionDialog, boolean>>(MatDialogRef);
  private readonly fb = inject(FormBuilder).nonNullable;
  private readonly current = this.data.encryption;

  protected readonly busy = signal(false);
  protected readonly error = signal<string | null>(null);
  protected readonly form = this.fb.group({
    enabled: [this.current !== null],
    type: [this.current?.algorithm === 'aws:kms' ? 'sse-kms' : 'sse-s3'],
    key: [this.current?.kmsMasterKeyID ?? ''],
  });
  protected readonly state = toSignal(this.form.valueChanges, {
    initialValue: this.form.getRawValue(),
  });

  protected async submit(): Promise<void> {
    if (this.busy()) {
      return;
    }
    const { enabled, type, key } = this.form.getRawValue();
    this.busy.set(true);
    this.error.set(null);
    try {
      await this.data.save(
        enabled
          ? {
              encType: type === 'sse-kms' ? 'sse-kms' : 'sse-s3',
              kmsKeyID: type === 'sse-kms' ? key.trim() : undefined,
            }
          : null,
      );
      this.ref.close(true);
    } catch (error) {
      this.error.set(toApiFailure(error).message);
      this.busy.set(false);
    }
  }
}
