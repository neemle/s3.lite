import { DatePipe } from '@angular/common';
import {
  ChangeDetectionStrategy,
  Component,
  computed,
  input,
  output,
} from '@angular/core';
import { MatCheckbox } from '@angular/material/checkbox';
import { MatIcon } from '@angular/material/icon';
import { MatSort, MatSortHeader, Sort } from '@angular/material/sort';
import {
  MatCell,
  MatCellDef,
  MatColumnDef,
  MatHeaderCell,
  MatHeaderCellDef,
  MatHeaderRow,
  MatHeaderRowDef,
  MatRow,
  MatRowDef,
  MatTable,
} from '@angular/material/table';
import { formatBytes } from '../data/format-bytes';
import { iconFor } from '../data/file-icon';
import { SortField, SortState } from '../data/object-list';
import { displayName } from '../data/object-path';
import { ObjectRow } from '../data/object-row';

const BASE_COLUMNS = ['select', 'name', 'lastModified', 'size'];
const VERSION_COLUMNS = ['select', 'name', 'version', 'lastModified', 'size'];

/** The object table: sortable columns, multi-select checkboxes and folder/file activation. */
@Component({
  selector: 'app-object-table',
  imports: [
    DatePipe,
    MatCheckbox,
    MatIcon,
    MatSort,
    MatSortHeader,
    MatTable,
    MatColumnDef,
    MatHeaderCell,
    MatHeaderCellDef,
    MatCell,
    MatCellDef,
    MatHeaderRow,
    MatHeaderRowDef,
    MatRow,
    MatRowDef,
  ],
  templateUrl: './object-table.html',
  styleUrl: './object-table.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class ObjectTable {
  readonly rows = input.required<readonly ObjectRow[]>();
  readonly prefix = input('');
  readonly selected = input<ReadonlySet<string>>(new Set());
  readonly activeKey = input('');
  readonly versions = input(false);
  readonly sort = input.required<SortState>();
  readonly loading = input(false);
  readonly emptyMessage = input('This location is empty.');

  readonly selectedChange = output<ReadonlySet<string>>();
  readonly sortChange = output<SortState>();
  readonly open = output<ObjectRow>();

  protected readonly columns = computed(() =>
    this.versions() ? VERSION_COLUMNS : BASE_COLUMNS,
  );
  protected readonly allSelected = computed(
    () =>
      this.rows().length > 0 &&
      this.rows().every((row) => this.selected().has(row.id)),
  );
  protected readonly someSelected = computed(
    () => this.selected().size > 0 && !this.allSelected(),
  );

  protected readonly trackRow = (_: number, row: ObjectRow): string => row.id;

  protected name(row: ObjectRow): string {
    return displayName(row.key, this.prefix());
  }

  protected icon(row: ObjectRow): string {
    return iconFor(row.key);
  }

  protected size(row: ObjectRow): string {
    return row.folder ? '-' : formatBytes(row.size);
  }

  protected toggleAll(): void {
    this.selectedChange.emit(
      this.allSelected()
        ? new Set()
        : new Set(this.rows().map((row) => row.id)),
    );
  }

  protected toggle(row: ObjectRow): void {
    const next = new Set(this.selected());
    if (!next.delete(row.id)) {
      next.add(row.id);
    }
    this.selectedChange.emit(next);
  }

  protected onSort(event: Sort): void {
    const field = (event.active || 'name') as SortField;
    this.sortChange.emit({ field, direction: event.direction || 'asc' });
  }
}
