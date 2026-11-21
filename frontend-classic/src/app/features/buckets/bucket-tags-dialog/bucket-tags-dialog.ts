// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import {
  ChangeDetectionStrategy,
  Component,
  inject,
  signal,
} from '@angular/core';
import {
  FormArray,
  FormBuilder,
  ReactiveFormsModule,
  Validators,
} from '@angular/forms';
import { MatButton, MatIconButton } from '@angular/material/button';
import {
  MAT_DIALOG_DATA,
  MatDialogActions,
  MatDialogClose,
  MatDialogContent,
  MatDialogRef,
  MatDialogTitle,
} from '@angular/material/dialog';
import { MatFormField, MatLabel } from '@angular/material/form-field';
import { MatIcon } from '@angular/material/icon';
import { MatInput } from '@angular/material/input';
import { toApiFailure } from '../../../core/http/api-failure';
import { ErrorBanner } from '../../../shared/error-banner/error-banner';

export interface BucketTagsDialogData {
  /** The tags the bucket has now. */
  readonly tags: Readonly<Record<string, string>>;
  /** Replaces the tags of the bucket with these. */
  readonly save: (tags: Record<string, string>) => Promise<void>;
}

/** Edit the tags of a bucket as a list of name and value rows. Closes with `true` once saved. */
@Component({
  selector: 'app-bucket-tags-dialog',
  imports: [
    ErrorBanner,
    MatButton,
    MatDialogActions,
    MatDialogClose,
    MatDialogContent,
    MatDialogTitle,
    MatFormField,
    MatIcon,
    MatIconButton,
    MatInput,
    MatLabel,
    ReactiveFormsModule,
  ],
  templateUrl: './bucket-tags-dialog.html',
  styleUrl: '../bucket-dialog.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class BucketTagsDialog {
  private readonly data = inject<BucketTagsDialogData>(MAT_DIALOG_DATA);
  private readonly ref =
    inject<MatDialogRef<BucketTagsDialog, boolean>>(MatDialogRef);
  private readonly fb = inject(FormBuilder).nonNullable;

  protected readonly busy = signal(false);
  protected readonly error = signal<string | null>(null);
  protected readonly rows: FormArray = this.fb.array(
    Object.entries(this.data.tags).map(([name, value]) =>
      this.row(name, value),
    ),
  );

  protected readonly form = this.fb.group({ rows: this.rows });

  protected add(): void {
    this.rows.push(this.row('', ''));
  }

  protected remove(index: number): void {
    this.rows.removeAt(index);
  }

  protected async submit(): Promise<void> {
    if (this.rows.invalid || this.busy()) {
      return;
    }
    const tags = Object.fromEntries(
      (this.rows.getRawValue() as { name: string; value: string }[]).map(
        (row) => [row.name.trim(), row.value],
      ),
    );
    this.busy.set(true);
    this.error.set(null);
    try {
      await this.data.save(tags);
      this.ref.close(true);
    } catch (error) {
      this.error.set(toApiFailure(error).message);
      this.busy.set(false);
    }
  }

  private row(name: string, value: string) {
    return this.fb.group({
      name: [name, [Validators.required, Validators.maxLength(128)]],
      value: [value, [Validators.maxLength(256)]],
    });
  }
}
