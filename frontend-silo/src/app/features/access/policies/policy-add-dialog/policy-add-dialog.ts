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
  MatDialogActions,
  MatDialogClose,
  MatDialogContent,
  MatDialogRef,
  MatDialogTitle,
} from '@angular/material/dialog';
import { MatFormField, MatLabel } from '@angular/material/form-field';
import { MatInput } from '@angular/material/input';
import { NotificationService } from '../../../../core/layout/notification.service';
import { JsonEditor } from '../../common/json-editor/json-editor';
import { EMPTY_POLICY, jsonError } from '../../common/json-text';
import { PoliciesStore } from '../policies.store';

/** Create a policy from a name and a JSON document; closes with the new name. */
@Component({
  selector: 'app-policy-add-dialog',
  imports: [
    FormsModule,
    JsonEditor,
    MatButton,
    MatDialogActions,
    MatDialogClose,
    MatDialogContent,
    MatDialogTitle,
    MatFormField,
    MatInput,
    MatLabel,
  ],
  templateUrl: './policy-add-dialog.html',
  styleUrl: './policy-add-dialog.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class PolicyAddDialog {
  private readonly store = inject(PoliciesStore);
  private readonly ref = inject(MatDialogRef<PolicyAddDialog, string>);
  private readonly notify = inject(NotificationService);

  protected readonly name = signal('');
  protected readonly document = signal(EMPTY_POLICY);
  protected readonly saving = signal(false);
  protected readonly valid = computed(
    () => this.name().trim() !== '' && jsonError(this.document()) === null,
  );

  protected async save(): Promise<void> {
    if (!this.valid() || this.saving()) {
      return;
    }
    this.saving.set(true);
    const name = this.name().trim();
    try {
      await this.store.add(name, this.document());
      this.ref.close(name);
    } catch (failure) {
      this.notify.error(failure);
      this.saving.set(false);
    }
  }
}
