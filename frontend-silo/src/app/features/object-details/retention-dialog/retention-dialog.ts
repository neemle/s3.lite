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
  MatDialogModule,
  MatDialogRef,
} from '@angular/material/dialog';
import { MatFormField, MatLabel } from '@angular/material/form-field';
import { MatInput } from '@angular/material/input';
import { MatRadioButton, MatRadioGroup } from '@angular/material/radio';
import { MatSlideToggle } from '@angular/material/slide-toggle';
import { GetBucketRetentionConfigBody } from '../../../api/models/get-bucket-retention-config-body';
import { ObjectRetentionMode } from '../../../api/models/object-retention-mode';
import { ObjectMutations } from '../data/object-mutations';
import { targetRef } from '../logic/target-ref';
import { ObjectTarget } from '../object-details.types';
import { dateInputValue, isFutureDay, tomorrow } from './retention-date';

export interface RetentionDialogData extends ObjectTarget {
  readonly defaults: GetBucketRetentionConfigBody | null;
}

/** Set or lift the retention of one object version (React: SetRetention). Closes with true when saved. */
@Component({
  selector: 'app-retention-dialog',
  imports: [
    MatDialogModule,
    MatButton,
    MatFormField,
    MatLabel,
    MatInput,
    MatRadioGroup,
    MatRadioButton,
    MatSlideToggle,
  ],
  templateUrl: './retention-dialog.html',
  styleUrl: './retention-dialog.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class RetentionDialog {
  private readonly data = inject<RetentionDialogData>(MAT_DIALOG_DATA);
  private readonly dialogRef =
    inject<MatDialogRef<RetentionDialog, boolean>>(MatDialogRef);
  private readonly mutations = inject(ObjectMutations);
  private readonly object = this.data.object;

  protected readonly name = this.object.name ?? '';
  protected readonly configured = !!this.object.retention_mode;
  protected readonly minDate = tomorrow();
  protected readonly enabled = signal(true);
  protected readonly mode = signal<ObjectRetentionMode>(this.initialMode());
  protected readonly date = signal(
    dateInputValue(this.object.retention_until_date),
  );
  protected readonly saving = signal(false);

  /** Only governance retention may be lifted; compliance can merely be extended. */
  protected readonly canDisable =
    this.configured && this.mode() === 'governance';
  protected readonly modeLocked = computed(
    () => this.configured || !this.enabled(),
  );
  protected readonly valid = computed(
    () => !this.enabled() || isFutureDay(this.date()),
  );

  protected setMode(value: string): void {
    this.mode.set(value === 'compliance' ? 'compliance' : 'governance');
  }

  protected async save(): Promise<void> {
    this.saving.set(true);
    const saved = await this.apply();
    this.saving.set(false);
    if (saved) {
      this.dialogRef.close(true);
    }
  }

  private apply(): Promise<boolean> {
    const ref = targetRef(this.data);
    if (!this.enabled()) {
      return this.mutations.clearRetention(ref);
    }
    return this.mutations.setRetention(
      ref,
      this.mode(),
      `${this.date()}T23:59:59Z`,
    );
  }

  private initialMode(): ObjectRetentionMode {
    const current = (
      this.object.retention_mode ??
      this.data.defaults?.mode ??
      ''
    ).toLowerCase();
    return current === 'compliance' ? 'compliance' : 'governance';
  }
}
