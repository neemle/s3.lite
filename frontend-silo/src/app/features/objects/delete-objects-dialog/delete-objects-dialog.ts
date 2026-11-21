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
  MatDialogContent,
  MatDialogRef,
  MatDialogTitle,
} from '@angular/material/dialog';
import { MatProgressSpinner } from '@angular/material/progress-spinner';
import { MatSlideToggle } from '@angular/material/slide-toggle';
import { toApiFailure } from '../../../core/http/api-failure';
import { ErrorBanner } from '../../../shared/error-banner/error-banner';
import { DeleteOptions } from '../data/object-actions';

export interface DeleteObjectsData {
  readonly count: number;
  /** The bucket keeps versions, so "delete all versions" is meaningful. */
  readonly versioned: boolean;
  /** The listing already shows single versions: deleting removes exactly those. */
  readonly versionsMode: boolean;
  readonly canBypass: boolean;
  readonly run: (options: DeleteOptions) => Promise<void>;
}

/** Confirms a delete (single, multiple, optionally all versions) and runs it. */
@Component({
  selector: 'app-delete-objects-dialog',
  imports: [
    MatButton,
    MatDialogTitle,
    MatDialogContent,
    MatDialogActions,
    MatProgressSpinner,
    MatSlideToggle,
    ErrorBanner,
  ],
  templateUrl: './delete-objects-dialog.html',
  styleUrl: './delete-objects-dialog.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class DeleteObjectsDialog {
  protected readonly data = inject<DeleteObjectsData>(MAT_DIALOG_DATA);
  private readonly ref =
    inject<MatDialogRef<DeleteObjectsDialog, boolean>>(MatDialogRef);

  protected readonly allVersions = signal(false);
  protected readonly bypass = signal(false);
  protected readonly busy = signal(false);
  protected readonly error = signal<{ message: string; detail: string } | null>(
    null,
  );

  protected cancel(): void {
    this.ref.close(false);
  }

  protected async confirm(): Promise<void> {
    this.busy.set(true);
    this.error.set(null);
    try {
      await this.data.run({
        allVersions: this.allVersions(),
        bypass: this.allVersions() && this.bypass(),
      });
      this.ref.close(true);
    } catch (error: unknown) {
      const failure = toApiFailure(error);
      this.error.set({ message: failure.message, detail: failure.detail });
      this.busy.set(false);
    }
  }
}
