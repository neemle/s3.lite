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
import { MatFormField, MatHint, MatLabel } from '@angular/material/form-field';
import { MatInput } from '@angular/material/input';
import { MatOption, MatSelect } from '@angular/material/select';
import { MatSlideToggle } from '@angular/material/slide-toggle';
import { map, startWith } from 'rxjs';
import { NotificationService } from '../../../../core/layout/notification.service';
import {
  BANDWIDTH_UNITS,
  BandwidthUnit,
  ReplicationForm,
  SyncMode,
} from '../replication-request';

export interface AddReplicationData {
  readonly nextPriority: number;
  readonly save: (form: ReplicationForm) => Promise<void>;
}

/** Add a replication rule together with its remote target. */
@Component({
  selector: 'app-bucket-add-replication-dialog',
  imports: [
    MatButton,
    MatCheckbox,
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
    MatSlideToggle,
    ReactiveFormsModule,
  ],
  templateUrl: './add-replication-dialog.html',
  styleUrl: './add-replication-dialog.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class AddReplicationDialog {
  private readonly data = inject<AddReplicationData>(MAT_DIALOG_DATA);
  private readonly ref = inject(MatDialogRef<AddReplicationDialog>);
  private readonly notify = inject(NotificationService);
  private readonly fb = inject(FormBuilder).nonNullable;

  protected readonly units = BANDWIDTH_UNITS;
  protected readonly saving = signal(false);
  protected readonly form = this.fb.group({
    priority: [
      this.data.nextPriority,
      [Validators.required, Validators.min(1)],
    ],
    targetUrl: ['', Validators.required],
    useTls: true,
    accessKey: ['', [Validators.required, Validators.minLength(3)]],
    secretKey: ['', [Validators.required, Validators.minLength(8)]],
    targetBucket: ['', [Validators.required, Validators.minLength(3)]],
    region: '',
    syncMode: 'async' as SyncMode,
    bandwidth: [100, Validators.min(0)],
    bandwidthUnit: 'Gi' as BandwidthUnit,
    healthCheckPeriod: [60, [Validators.required, Validators.min(0)]],
    storageClass: '',
    prefix: '',
    tags: '',
    replicateDeleteMarkers: true,
    replicateDeletes: true,
    replicateMetadata: true,
    replicateExistingObjects: true,
  });

  private readonly value = toSignal(
    this.form.valueChanges.pipe(
      startWith(null),
      map(() => ({ ...this.form.getRawValue(), valid: this.form.valid })),
    ),
    { requireSync: true },
  );
  protected readonly isAsync = computed(
    () => this.value().syncMode === 'async',
  );
  protected readonly valid = computed(() => this.value().valid);

  protected async save(): Promise<void> {
    if (!this.valid() || this.saving()) {
      return;
    }
    this.saving.set(true);
    try {
      await this.data.save(this.form.getRawValue());
      this.ref.close(true);
    } catch (failure) {
      this.notify.error(failure);
      this.saving.set(false);
    }
  }
}
