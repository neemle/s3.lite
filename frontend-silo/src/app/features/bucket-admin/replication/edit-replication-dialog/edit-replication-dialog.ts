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
  OnInit,
  computed,
  inject,
  signal,
} from '@angular/core';
import { toSignal } from '@angular/core/rxjs-interop';
import { FormBuilder, ReactiveFormsModule, Validators } from '@angular/forms';
import { MatButton } from '@angular/material/button';
import { MatCheckbox } from '@angular/material/checkbox';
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
import { MatSlideToggle } from '@angular/material/slide-toggle';
import { map, startWith } from 'rxjs';
import { BucketReplicationRule } from '../../../../api/models/bucket-replication-rule';
import { MultiBucketReplicationEdit } from '../../../../api/models/multi-bucket-replication-edit';
import { NotificationService } from '../../../../core/layout/notification.service';
import { toApiFailure } from '../../../../core/http/api-failure';
import { ErrorBanner } from '../../../../shared/error-banner/error-banner';
import { LoadingState } from '../../../../shared/loading-state/loading-state';
import { destinationName } from '../replication-request';

export interface EditReplicationData {
  readonly ruleId: string;
  readonly load: () => Promise<BucketReplicationRule>;
  readonly save: (edit: MultiBucketReplicationEdit) => Promise<void>;
}

/** Edit one replication rule (state, priority, storage class, filters, replication options). */
@Component({
  selector: 'app-bucket-edit-replication-dialog',
  imports: [
    ErrorBanner,
    LoadingState,
    MatButton,
    MatCheckbox,
    MatDialogActions,
    MatDialogClose,
    MatDialogContent,
    MatDialogTitle,
    MatFormField,
    MatInput,
    MatLabel,
    MatSlideToggle,
    ReactiveFormsModule,
  ],
  templateUrl: './edit-replication-dialog.html',
  styleUrl: './edit-replication-dialog.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class EditReplicationDialog implements OnInit {
  protected readonly data = inject<EditReplicationData>(MAT_DIALOG_DATA);
  private readonly ref = inject(MatDialogRef<EditReplicationDialog>);
  private readonly notify = inject(NotificationService);
  private readonly fb = inject(FormBuilder).nonNullable;

  protected readonly loading = signal(true);
  protected readonly loadError = signal('');
  protected readonly saving = signal(false);
  protected readonly destination = signal('');
  private destinationArn = '';
  protected readonly form = this.fb.group({
    ruleState: false,
    priority: [1, [Validators.required, Validators.min(1)]],
    storageClass: '',
    prefix: '',
    tags: '',
    replicateExistingObjects: false,
    replicateMetadata: false,
    replicateDeletes: false,
    replicateDeleteMarkers: false,
  });
  private readonly status = toSignal(
    this.form.statusChanges.pipe(
      startWith(null),
      map(() => this.form.valid),
    ),
    { requireSync: true },
  );
  protected readonly canSave = computed(
    () => this.status() && !this.loading() && !this.saving(),
  );

  async ngOnInit(): Promise<void> {
    try {
      this.apply(await this.data.load());
    } catch (failure) {
      this.loadError.set(toApiFailure(failure).message);
    } finally {
      this.loading.set(false);
    }
  }

  private apply(rule: BucketReplicationRule): void {
    this.destinationArn = rule.destination?.bucket ?? '';
    this.destination.set(destinationName(this.destinationArn));
    this.form.setValue({
      ruleState: rule.status === 'Enabled',
      priority: rule.priority ?? 1,
      storageClass: rule.storageClass ?? '',
      prefix: rule.prefix ?? '',
      tags: rule.tags ?? '',
      replicateExistingObjects: !!rule.existingObjects,
      replicateMetadata: !!rule.metadata_replication,
      replicateDeletes: !!rule.deletes_replication,
      replicateDeleteMarkers: !!rule.delete_marker_replication,
    });
  }

  protected async save(): Promise<void> {
    if (!this.canSave()) {
      return;
    }
    this.saving.set(true);
    try {
      await this.data.save({
        ...this.form.getRawValue(),
        arn: this.destinationArn,
      });
      this.ref.close(true);
    } catch (failure) {
      this.notify.error(failure);
      this.saving.set(false);
    }
  }
}
