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
import { MatFormField, MatHint, MatLabel } from '@angular/material/form-field';
import { MatInput } from '@angular/material/input';
import { MatOption, MatSelect } from '@angular/material/select';
import { NotificationService } from '../../../../core/layout/notification.service';
import { ACCESS_LEVELS, AccessLevel } from '../access-rules.store';

export interface AccessRuleDialogData {
  /** Set when editing: the prefix is then fixed. */
  readonly prefix: string | null;
  readonly access: AccessLevel;
  readonly save: (prefix: string, access: AccessLevel) => Promise<void>;
}

/** Add or edit one anonymous access rule. */
@Component({
  selector: 'app-bucket-access-rule-dialog',
  imports: [
    FormsModule,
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
  ],
  templateUrl: './access-rule-dialog.html',
  styleUrl: './access-rule-dialog.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class AccessRuleDialog {
  protected readonly data = inject<AccessRuleDialogData>(MAT_DIALOG_DATA);
  private readonly ref = inject(MatDialogRef<AccessRuleDialog>);
  private readonly notify = inject(NotificationService);

  protected readonly levels = ACCESS_LEVELS;
  protected readonly editing = this.data.prefix !== null;
  protected readonly prefix = signal(this.data.prefix ?? '');
  protected readonly access = signal<AccessLevel>(this.data.access);
  protected readonly saving = signal(false);
  protected readonly valid = computed(() => this.prefix().trim() !== '');

  protected async save(): Promise<void> {
    if (!this.valid() || this.saving()) {
      return;
    }
    this.saving.set(true);
    try {
      await this.data.save(this.prefix().trim(), this.access());
      this.ref.close(true);
    } catch (failure) {
      this.notify.error(failure);
      this.saving.set(false);
    }
  }
}
