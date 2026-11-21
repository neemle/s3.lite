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
import { MatButton } from '@angular/material/button';
import {
  MAT_DIALOG_DATA,
  MatDialogActions,
  MatDialogClose,
  MatDialogContent,
  MatDialogRef,
  MatDialogTitle,
} from '@angular/material/dialog';
import { NotificationService } from '../../../../core/layout/notification.service';
import { PickerList } from '../picker-list/picker-list';

export interface SelectionDialogData {
  readonly title: string;
  /** Read-only line above the picker, e.g. "Selected User". */
  readonly subjectLabel: string;
  readonly subject: string;
  readonly itemsLabel: string;
  readonly emptyText: string;
  readonly initial: readonly string[];
  /** Smallest number of selected items that may be saved (0 allows clearing). */
  readonly minimum: number;
  readonly load: () => Promise<readonly string[]>;
  readonly save: (selected: readonly string[]) => Promise<void>;
}

/** Pick names from a fetched list and save them; used for groups, policies and members. */
@Component({
  selector: 'app-identity-selection-dialog',
  imports: [
    MatButton,
    MatDialogActions,
    MatDialogClose,
    MatDialogContent,
    MatDialogTitle,
    PickerList,
  ],
  templateUrl: './selection-dialog.html',
  styleUrl: './selection-dialog.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class SelectionDialog {
  protected readonly data = inject<SelectionDialogData>(MAT_DIALOG_DATA);
  private readonly ref = inject(MatDialogRef<SelectionDialog, boolean>);
  private readonly notify = inject(NotificationService);

  protected readonly selected = signal<readonly string[]>(this.data.initial);
  protected readonly saving = signal(false);
  protected readonly valid = computed(
    () => this.selected().length >= this.data.minimum,
  );

  protected reset(): void {
    this.selected.set(this.data.initial);
  }

  protected async save(): Promise<void> {
    if (!this.valid() || this.saving()) {
      return;
    }
    this.saving.set(true);
    try {
      await this.data.save(this.selected());
      this.ref.close(true);
    } catch (failure) {
      this.notify.error(failure);
      this.saving.set(false);
    }
  }
}
