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
