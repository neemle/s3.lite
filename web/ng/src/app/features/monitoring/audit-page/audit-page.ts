import {
  ChangeDetectionStrategy,
  Component,
  OnInit,
  computed,
  inject,
  signal,
} from '@angular/core';
import { MatButton } from '@angular/material/button';
import { MatDialog } from '@angular/material/dialog';
import { MatExpansionModule } from '@angular/material/expansion';
import { MatFormField, MatLabel } from '@angular/material/form-field';
import { MatIcon } from '@angular/material/icon';
import { MatInput } from '@angular/material/input';
import { MatOption, MatSelect } from '@angular/material/select';
import { MatTableModule } from '@angular/material/table';
import { PermissionService } from '../../../core/permissions/permission.service';
import { SCOPES } from '../../../core/permissions/scopes';
import { ErrorBanner } from '../../../shared/error-banner/error-banner';
import { LoadingState } from '../../../shared/loading-state/loading-state';
import { PageHeader } from '../../../shared/page-header/page-header';
import {
  AUDIT_LABELS,
  AuditColumn,
  AuditRecord,
  DEFAULT_AUDIT_COLUMNS,
  FILTER_FIELDS,
  FilterKey,
  cellText,
} from '../data/audit-log';
import { AUDIT_RANGES, AuditStore } from '../data/audit-store';
import { AuditDetailDialog } from '../audit-detail-dialog/audit-detail-dialog';
import { UnavailableState } from '../unavailable-state/unavailable-state';

const ALL_COLUMNS = Object.keys(AUDIT_LABELS) as AuditColumn[];

/** Request-info audit log search with filters, column chooser, paging and a detail dialog. */
@Component({
  selector: 'app-audit-page',
  imports: [
    ErrorBanner,
    LoadingState,
    MatButton,
    MatExpansionModule,
    MatFormField,
    MatIcon,
    MatInput,
    MatLabel,
    MatOption,
    MatSelect,
    MatTableModule,
    PageHeader,
    UnavailableState,
  ],
  providers: [AuditStore],
  templateUrl: './audit-page.html',
  styleUrl: './audit-page.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class AuditPage implements OnInit {
  protected readonly store = inject(AuditStore);
  private readonly permissions = inject(PermissionService);
  private readonly dialog = inject(MatDialog);

  protected readonly ranges = AUDIT_RANGES;
  protected readonly fields = FILTER_FIELDS;
  protected readonly allColumns = ALL_COLUMNS;
  protected readonly labels = AUDIT_LABELS;
  protected readonly shown = signal<readonly AuditColumn[]>(
    DEFAULT_AUDIT_COLUMNS,
  );
  protected readonly columns = computed(() =>
    ALL_COLUMNS.filter((column) => this.shown().includes(column)),
  );
  protected readonly allowed = () =>
    this.permissions.can(SCOPES.adminHealthInfo);

  ngOnInit(): void {
    if (this.allowed()) {
      void this.store.search();
    }
  }

  protected text(record: AuditRecord, column: AuditColumn): string {
    return cellText(record, column);
  }

  protected setFilter(key: FilterKey, event: Event): void {
    const value = (event.target as HTMLInputElement).value;
    this.store.filters.update((filters) => ({ ...filters, [key]: value }));
  }

  protected toggleOrder(): void {
    this.store.newestFirst.update((value) => !value);
    void this.store.search();
  }

  protected open(record: AuditRecord): void {
    this.dialog.open<AuditDetailDialog, AuditRecord>(AuditDetailDialog, {
      data: record,
      width: '640px',
    });
  }
}
