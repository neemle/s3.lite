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
import { ChangeDetectionStrategy, Component, inject } from '@angular/core';
import { MatButton } from '@angular/material/button';
import {
  MAT_DIALOG_DATA,
  MatDialogActions,
  MatDialogClose,
  MatDialogContent,
  MatDialogTitle,
} from '@angular/material/dialog';
import {
  AUDIT_LABELS,
  AuditColumn,
  AuditRecord,
  cellText,
} from '../data/audit-log';

interface Row {
  readonly label: string;
  readonly value: string;
}

/** Every field of one audit record. */
@Component({
  selector: 'app-audit-detail-dialog',
  imports: [
    MatButton,
    MatDialogActions,
    MatDialogClose,
    MatDialogContent,
    MatDialogTitle,
  ],
  templateUrl: './audit-detail-dialog.html',
  styleUrl: './audit-detail-dialog.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class AuditDetailDialog {
  private readonly record = inject<AuditRecord>(MAT_DIALOG_DATA);

  protected readonly rows: readonly Row[] = (
    Object.keys(AUDIT_LABELS) as AuditColumn[]
  ).map((column) => ({
    label: AUDIT_LABELS[column],
    value: cellText(this.record, column),
  }));
}
