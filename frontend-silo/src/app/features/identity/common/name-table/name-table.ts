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
  input,
  model,
  signal,
} from '@angular/core';
import { MatCheckbox } from '@angular/material/checkbox';
import {
  MatFormField,
  MatLabel,
  MatPrefix,
} from '@angular/material/form-field';
import { MatIcon } from '@angular/material/icon';
import { MatInput } from '@angular/material/input';
import { MatPaginator, PageEvent } from '@angular/material/paginator';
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
import { RouterLink } from '@angular/router';
import { filterNames } from '../names';

const PAGE_SIZES = [10, 25, 50];

/** One-column table of names with search, sort, paging, optional selection and a link per row. */
@Component({
  selector: 'app-identity-name-table',
  imports: [
    MatCell,
    MatCellDef,
    MatCheckbox,
    MatColumnDef,
    MatFormField,
    MatHeaderCell,
    MatHeaderCellDef,
    MatHeaderRow,
    MatHeaderRowDef,
    MatIcon,
    MatInput,
    MatLabel,
    MatPaginator,
    MatPrefix,
    MatRow,
    MatRowDef,
    MatSort,
    MatSortHeader,
    MatTable,
    RouterLink,
  ],
  templateUrl: './name-table.html',
  styleUrl: './name-table.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class NameTable {
  readonly names = input.required<readonly string[]>();
  readonly heading = input('Name');
  readonly searchLabel = input('Search');
  readonly emptyText = input('Nothing to show.');
  /** Route prefix; each name links to `[prefix, name]`. Null renders plain text. */
  readonly linkPrefix = input<string | null>(null);
  readonly linkDisabled = input(false);
  readonly selectable = input(false);
  readonly selected = model<readonly string[]>([]);

  protected readonly pageSizes = PAGE_SIZES;
  protected readonly term = signal('');
  protected readonly sort = signal<Sort>({ active: 'name', direction: 'asc' });
  protected readonly pageIndex = signal(0);
  protected readonly pageSize = signal(PAGE_SIZES[0]);

  protected readonly columns = computed(() =>
    this.selectable() ? ['select', 'name'] : ['name'],
  );
  protected readonly matches = computed(() => {
    const found = [...filterNames(this.names(), this.term())];
    found.sort((a, b) => a.localeCompare(b));
    return this.sort().direction === 'desc' ? found.reverse() : found;
  });
  protected readonly rows = computed(() => {
    const start = this.pageIndex() * this.pageSize();
    return this.matches().slice(start, start + this.pageSize());
  });
  protected readonly allChecked = computed(
    () => this.rows().length > 0 && this.rows().every((n) => this.isChecked(n)),
  );
  protected readonly someChecked = computed(
    () => !this.allChecked() && this.rows().some((n) => this.isChecked(n)),
  );

  protected search(event: Event): void {
    this.term.set((event.target as HTMLInputElement).value);
    this.pageIndex.set(0);
  }

  protected changePage(event: PageEvent): void {
    this.pageIndex.set(event.pageIndex);
    this.pageSize.set(event.pageSize);
  }

  protected isChecked(name: string): boolean {
    return this.selected().includes(name);
  }

  protected toggle(name: string, checked: boolean): void {
    const rest = this.selected().filter((s) => s !== name);
    this.selected.set(checked ? [...rest, name] : rest);
  }

  /** The header checkbox selects or clears the rows of the current page. */
  protected toggleAll(checked: boolean): void {
    const page = this.rows();
    const rest = this.selected().filter((s) => !page.includes(s));
    this.selected.set(checked ? [...rest, ...page] : rest);
  }
}
