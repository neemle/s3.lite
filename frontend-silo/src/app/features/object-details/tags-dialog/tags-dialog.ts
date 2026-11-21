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
import { MatButton, MatIconButton } from '@angular/material/button';
import {
  MAT_DIALOG_DATA,
  MatDialogModule,
  MatDialogRef,
} from '@angular/material/dialog';
import { MatFormField, MatLabel } from '@angular/material/form-field';
import { MatIcon } from '@angular/material/icon';
import { MatInput } from '@angular/material/input';
import { ObjectMutations } from '../data/object-mutations';
import { targetRef } from '../logic/target-ref';
import { ObjectTarget } from '../object-details.types';
import { TagRow, tagsError, toRows, toTagMap } from './tag-rows';

/** Edit all tags of one object version at once (React: TagsModal). Closes with true when saved. */
@Component({
  selector: 'app-tags-dialog',
  imports: [
    MatDialogModule,
    MatButton,
    MatIconButton,
    MatFormField,
    MatLabel,
    MatInput,
    MatIcon,
  ],
  templateUrl: './tags-dialog.html',
  styleUrl: './tags-dialog.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class TagsDialog {
  private readonly target = inject<ObjectTarget>(MAT_DIALOG_DATA);
  private readonly dialogRef =
    inject<MatDialogRef<TagsDialog, boolean>>(MatDialogRef);
  private readonly mutations = inject(ObjectMutations);

  protected readonly rows = signal<readonly TagRow[]>(
    toRows(this.target.object.tags),
  );
  protected readonly saving = signal(false);
  protected readonly error = computed(() => tagsError(this.rows()));
  protected readonly name = this.target.object.name ?? '';

  protected add(): void {
    this.rows.update((rows) => [...rows, { key: '', value: '' }]);
  }

  protected remove(index: number): void {
    this.rows.update((rows) => rows.filter((_, i) => i !== index));
  }

  protected edit(index: number, field: keyof TagRow, value: string): void {
    this.rows.update((rows) =>
      rows.map((row, i) => (i === index ? { ...row, [field]: value } : row)),
    );
  }

  protected async save(): Promise<void> {
    this.saving.set(true);
    const saved = await this.mutations.setTags(
      targetRef(this.target),
      toTagMap(this.rows()),
    );
    this.saving.set(false);
    if (saved) {
      this.dialogRef.close(true);
    }
  }
}
