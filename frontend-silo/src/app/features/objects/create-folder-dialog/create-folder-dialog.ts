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
  inject,
  signal,
} from '@angular/core';
import { FormsModule } from '@angular/forms';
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
import { cleanFolderName } from '../data/object-path';

export interface CreateFolderData {
  readonly location: string;
  /** Keys directly below the current prefix, to reject names that clash with a file. */
  readonly existingKeys: readonly string[];
  readonly prefix: string;
}

/** Asks for a folder name; closes with the cleaned name (nested paths allowed). */
@Component({
  selector: 'app-create-folder-dialog',
  imports: [
    FormsModule,
    MatButton,
    MatDialogTitle,
    MatDialogContent,
    MatDialogActions,
    MatDialogClose,
    MatFormField,
    MatLabel,
    MatInput,
  ],
  templateUrl: './create-folder-dialog.html',
  styleUrl: './create-folder-dialog.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class CreateFolderDialog {
  protected readonly data = inject<CreateFolderData>(MAT_DIALOG_DATA);
  private readonly ref =
    inject<MatDialogRef<CreateFolderDialog, string>>(MatDialogRef);

  protected readonly name = signal('');
  protected readonly cleaned = computed(() => cleanFolderName(this.name()));
  protected readonly clash = computed(() =>
    this.data.existingKeys.includes(`${this.data.prefix}${this.cleaned()}`),
  );
  protected readonly valid = computed(
    () => this.cleaned() !== '' && !this.clash(),
  );

  protected submit(): void {
    if (this.valid()) {
      this.ref.close(this.cleaned());
    }
  }
}
