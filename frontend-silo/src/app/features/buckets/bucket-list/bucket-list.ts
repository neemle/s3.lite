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
import { MatButton, MatIconButton } from '@angular/material/button';
import { MatDialog } from '@angular/material/dialog';
import {
  MatFormField,
  MatLabel,
  MatPrefix,
} from '@angular/material/form-field';
import { MatIcon } from '@angular/material/icon';
import { MatInput } from '@angular/material/input';
import { MatPaginator, PageEvent } from '@angular/material/paginator';
import { MatProgressBar } from '@angular/material/progress-bar';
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
import { MatTooltip } from '@angular/material/tooltip';
import { RouterLink } from '@angular/router';
import { Bucket } from '../../../api/models/bucket';
import { NotificationService } from '../../../core/layout/notification.service';
import { ErrorBanner } from '../../../shared/error-banner/error-banner';
import { LoadingState } from '../../../shared/loading-state/loading-state';
import { PageHeader } from '../../../shared/page-header/page-header';
import {
  BucketDeleteDialog,
  BucketDeleteDialogData,
} from '../bucket-delete-dialog/bucket-delete-dialog';
import { formatBytes, usagePercent } from '../../../shared/bucket-format';
import { BucketPermissions } from '../bucket-permissions';
import { CreateBucketDialog } from '../../../shared/create-bucket-dialog/create-bucket-dialog';
import { BucketListStore } from '../../../shared/bucket-list-store';
import { BucketColumn, filterBuckets, sortBuckets } from './bucket-rows';

const PAGE_SIZES = [10, 25, 50];

/** Admin bucket list: search, sort, usage against quota, create and delete. */
@Component({
  selector: 'app-bucket-list',
  imports: [
    ErrorBanner,
    LoadingState,
    MatButton,
    MatCell,
    MatCellDef,
    MatColumnDef,
    MatFormField,
    MatHeaderCell,
    MatHeaderCellDef,
    MatHeaderRow,
    MatHeaderRowDef,
    MatIcon,
    MatIconButton,
    MatInput,
    MatLabel,
    MatPaginator,
    MatPrefix,
    MatProgressBar,
    MatRow,
    MatRowDef,
    MatSort,
    MatSortHeader,
    MatTable,
    MatTooltip,
    PageHeader,
    RouterLink,
  ],
  templateUrl: './bucket-list.html',
  styleUrl: './bucket-list.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class BucketList implements OnInit {
  protected readonly store = inject(BucketListStore);
  protected readonly permissions = inject(BucketPermissions);
  private readonly dialog = inject(MatDialog);
  private readonly notification = inject(NotificationService);

  protected readonly columns: readonly BucketColumn[] = [
    'name',
    'access',
    'objects',
    'usage',
    'quota',
    'actions',
  ];
  protected readonly pageSizes = PAGE_SIZES;
  protected readonly term = signal('');
  protected readonly sort = signal<Sort>({ active: 'name', direction: 'asc' });
  protected readonly pageIndex = signal(0);
  protected readonly pageSize = signal(PAGE_SIZES[0]);

  protected readonly matches = computed(() =>
    sortBuckets(filterBuckets(this.store.buckets(), this.term()), this.sort()),
  );
  protected readonly rows = computed(() => {
    const start = this.pageIndex() * this.pageSize();
    return this.matches().slice(start, start + this.pageSize());
  });

  ngOnInit(): void {
    void this.store.load();
  }

  protected search(event: Event): void {
    this.term.set((event.target as HTMLInputElement).value);
    this.pageIndex.set(0);
  }

  protected changePage(event: PageEvent): void {
    this.pageIndex.set(event.pageIndex);
    this.pageSize.set(event.pageSize);
  }

  protected size(bucket: Bucket): string {
    return formatBytes(bucket.size);
  }

  protected quota(bucket: Bucket): number | undefined {
    return bucket.details?.quota?.quota;
  }

  protected quotaText(bucket: Bucket): string {
    return formatBytes(this.quota(bucket));
  }

  protected percent(bucket: Bucket): number {
    return usagePercent(bucket.size, this.quota(bucket)) ?? 0;
  }

  protected create(): void {
    this.dialog
      .open<CreateBucketDialog, void, string>(CreateBucketDialog, {
        width: '560px',
      })
      .afterClosed()
      .subscribe(
        (name) => name && this.notification.info(`Bucket ${name} created`),
      );
  }

  protected remove(bucket: Bucket): void {
    const data: BucketDeleteDialogData = {
      name: bucket.name,
      action: () => this.store.remove(bucket.name),
    };
    this.dialog
      .open<BucketDeleteDialog, BucketDeleteDialogData, boolean>(
        BucketDeleteDialog,
        { data },
      )
      .afterClosed()
      .subscribe(
        (done) =>
          done && this.notification.info(`Bucket ${bucket.name} deleted`),
      );
  }
}
