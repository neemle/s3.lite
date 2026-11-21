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
import { MatButton } from '@angular/material/button';
import {
  MAT_DIALOG_DATA,
  MatDialogActions,
  MatDialogClose,
  MatDialogContent,
  MatDialogRef,
  MatDialogTitle,
} from '@angular/material/dialog';
import { toApiFailure } from '../../../core/http/api-failure';
import { ErrorBanner } from '../../../shared/error-banner/error-banner';

export interface BucketDeleteDialogData {
  readonly name: string;
  /** Performs the deletion; the dialog stays open and shows the failure when it rejects. */
  readonly action: () => Promise<void>;
}

/** Confirmation before a bucket is deleted. Closes with `true` once the deletion succeeded. */
@Component({
  selector: 'app-bucket-delete-dialog',
  imports: [
    ErrorBanner,
    MatButton,
    MatDialogActions,
    MatDialogClose,
    MatDialogContent,
    MatDialogTitle,
  ],
  templateUrl: './bucket-delete-dialog.html',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class BucketDeleteDialog {
  protected readonly data = inject<BucketDeleteDialogData>(MAT_DIALOG_DATA);
  private readonly ref =
    inject<MatDialogRef<BucketDeleteDialog, boolean>>(MatDialogRef);

  protected readonly busy = signal(false);
  protected readonly error = signal<string | null>(null);

  protected async confirm(): Promise<void> {
    this.busy.set(true);
    this.error.set(null);
    try {
      await this.data.action();
      this.ref.close(true);
    } catch (error) {
      this.error.set(toApiFailure(error).message);
      this.busy.set(false);
    }
  }
}
