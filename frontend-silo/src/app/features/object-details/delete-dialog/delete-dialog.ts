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
import { MatSlideToggle } from '@angular/material/slide-toggle';
import { ObjectMutations } from '../data/object-mutations';
import { targetRef } from '../logic/target-ref';
import { ObjectRef, ObjectTarget } from '../object-details.types';

export interface DeleteDialogData extends ObjectTarget {
  /** Delete only the shown version instead of the object. */
  readonly versionSpecific: boolean;
  /** The bucket keeps versions, so "delete all versions" is offered. */
  readonly versioned: boolean;
  /** The user may bypass a governance retention (and the bucket default is governance). */
  readonly canBypass: boolean;
}

/** Confirm deleting an object or one version of it (React: DeleteObject). Closes with true when deleted. */
@Component({
  selector: 'app-delete-dialog',
  imports: [MatDialogModule, MatButton, MatSlideToggle],
  templateUrl: './delete-dialog.html',
  styleUrl: './delete-dialog.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class DeleteDialog {
  protected readonly data = inject<DeleteDialogData>(MAT_DIALOG_DATA);
  private readonly dialogRef =
    inject<MatDialogRef<DeleteDialog, boolean>>(MatDialogRef);
  private readonly mutations = inject(ObjectMutations);

  protected readonly name = this.data.object.name ?? '';
  protected readonly versionId = this.data.versionSpecific
    ? (this.data.object.version_id ?? '')
    : '';
  protected readonly allVersions = signal(false);
  protected readonly bypass = signal(false);
  protected readonly deleting = signal(false);
  protected readonly showAllVersions =
    this.data.versioned && !this.data.versionSpecific;
  protected readonly showBypass = computed(
    () =>
      this.data.canBypass && (this.allVersions() || this.data.versionSpecific),
  );

  protected async confirm(): Promise<void> {
    this.deleting.set(true);
    const deleted = await this.mutations.deleteObject(this.reference(), {
      allVersions: this.allVersions(),
      bypassGovernance: this.showBypass() && this.bypass(),
    });
    this.deleting.set(false);
    if (deleted) {
      this.dialogRef.close(true);
    }
  }

  private reference(): ObjectRef {
    return { ...targetRef(this.data), versionId: this.versionId };
  }
}
