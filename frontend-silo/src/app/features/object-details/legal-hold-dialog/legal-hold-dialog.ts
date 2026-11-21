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
  MatDialogModule,
  MatDialogRef,
} from '@angular/material/dialog';
import { MatSlideToggle } from '@angular/material/slide-toggle';
import { ObjectMutations } from '../data/object-mutations';
import { isLegalHoldOn } from '../logic/format';
import { targetRef } from '../logic/target-ref';
import { ObjectTarget } from '../object-details.types';

/** Turn the legal hold of one object version on or off (React: SetLegalHoldModal). */
@Component({
  selector: 'app-legal-hold-dialog',
  imports: [MatDialogModule, MatButton, MatSlideToggle],
  templateUrl: './legal-hold-dialog.html',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class LegalHoldDialog {
  private readonly target = inject<ObjectTarget>(MAT_DIALOG_DATA);
  private readonly dialogRef =
    inject<MatDialogRef<LegalHoldDialog, boolean>>(MatDialogRef);
  private readonly mutations = inject(ObjectMutations);

  protected readonly name = this.target.object.name ?? '';
  protected readonly enabled = signal(
    isLegalHoldOn(this.target.object.legal_hold_status),
  );
  protected readonly saving = signal(false);

  protected async save(): Promise<void> {
    this.saving.set(true);
    const saved = await this.mutations.setLegalHold(
      targetRef(this.target),
      this.enabled(),
    );
    this.saving.set(false);
    if (saved) {
      this.dialogRef.close(true);
    }
  }
}
