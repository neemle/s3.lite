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
import { MatCheckbox } from '@angular/material/checkbox';
import { MatDialog } from '@angular/material/dialog';
import { MatIcon } from '@angular/material/icon';
import { MatPaginator } from '@angular/material/paginator';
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
import { ServiceAccountCreds } from '../../../../api/models/service-account-creds';
import { NotificationService } from '../../../../core/layout/notification.service';
import { ErrorBanner } from '../../../../shared/error-banner/error-banner';
import { LoadingState } from '../../../../shared/loading-state/loading-state';
import { PageHeader } from '../../../../shared/page-header/page-header';
import { confirmAction } from '../../../../shared/confirm-dialog/confirm-dialog-opener';
import { AccessPermissions } from '../../common/access-permissions';
import {
  CredentialsDialog,
  NewCredentials,
} from '../../common/credentials-dialog/credentials-dialog';
import { PAGE_SIZES, createPager } from '../../common/pager';
import { SearchField } from '../../common/search-field/search-field';
import { AccessKeyCreateDialog } from '../access-key-create-dialog/access-key-create-dialog';
import { AccessKeyRow, AccessKeysStore } from '../access-keys.store';
import { formatExpiry } from '../expiry';

/** Access keys (service accounts) of the signed-in user: search, create, bulk delete. */
@Component({
  selector: 'app-access-key-list',
  imports: [
    ErrorBanner,
    LoadingState,
    MatButton,
    MatCell,
    MatCellDef,
    MatCheckbox,
    MatColumnDef,
    MatHeaderCell,
    MatHeaderCellDef,
    MatHeaderRow,
    MatHeaderRowDef,
    MatIcon,
    MatIconButton,
    MatPaginator,
    MatRow,
    MatRowDef,
    MatTable,
    MatTooltip,
    PageHeader,
    RouterLink,
    SearchField,
  ],
  templateUrl: './access-key-list.html',
  styleUrl: './access-key-list.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class AccessKeyList implements OnInit {
  protected readonly store = inject(AccessKeysStore);
  protected readonly access = inject(AccessPermissions);
  private readonly dialog = inject(MatDialog);
  private readonly notify = inject(NotificationService);

  protected readonly columns = [
    'select',
    'accessKey',
    'expiration',
    'status',
    'name',
    'description',
    'actions',
  ];
  protected readonly pageSizes = PAGE_SIZES;
  protected readonly term = signal('');
  protected readonly selected = signal<ReadonlySet<string>>(new Set());
  protected readonly matches = computed(() => {
    const needle = this.term().trim().toLowerCase();
    return this.store
      .keys()
      .filter((k) =>
        [k.accessKey, k.name, k.description].some((text) =>
          (text ?? '').toLowerCase().includes(needle),
        ),
      );
  });
  protected readonly pager = createPager(this.matches);
  protected readonly allSelected = computed(
    () =>
      this.matches().length > 0 &&
      this.matches().every((k) => this.selected().has(k.accessKey ?? '')),
  );
  protected readonly emptyText = computed(() =>
    this.term() ? 'No access key matches the search.' : 'No access keys yet.',
  );

  ngOnInit(): void {
    void this.store.load();
  }

  protected search(term: string): void {
    this.term.set(term);
    this.pager.reset();
  }

  protected expiry(key: AccessKeyRow): string {
    return formatExpiry(key.expiration);
  }

  protected toggle(accessKey: string, checked: boolean): void {
    this.selected.update((set) => {
      const next = new Set(set);
      if (checked) {
        next.add(accessKey);
      } else {
        next.delete(accessKey);
      }
      return next;
    });
  }

  protected toggleAll(checked: boolean): void {
    const keys = this.matches().map((k) => k.accessKey ?? '');
    this.selected.set(checked ? new Set(keys) : new Set());
  }

  protected create(): void {
    this.dialog
      .open<AccessKeyCreateDialog, void, ServiceAccountCreds>(
        AccessKeyCreateDialog,
        { width: '640px', disableClose: true },
      )
      .afterClosed()
      .subscribe((creds) => creds && this.showCredentials(creds));
  }

  protected async remove(key: AccessKeyRow): Promise<void> {
    const accessKey = key.accessKey ?? '';
    const confirmed = await confirmAction(this.dialog, {
      title: 'Delete Access Key',
      message: `Are you sure you want to delete the access key ${accessKey}?`,
    });
    if (confirmed) {
      await this.run(() => this.store.remove(accessKey), 'Access key deleted');
    }
  }

  protected async removeSelected(): Promise<void> {
    const keys = [...this.selected()];
    const confirmed = await confirmAction(this.dialog, {
      title: 'Delete Selected Access Keys',
      message: `Are you sure you want to delete ${keys.length} access keys?`,
    });
    if (confirmed) {
      await this.run(
        () => this.store.removeMany(keys),
        'Access keys deleted successfully',
      );
    }
  }

  private async run(action: () => Promise<void>, done: string): Promise<void> {
    try {
      await action();
      this.selected.set(new Set());
      this.notify.info(done);
    } catch (failure) {
      this.notify.error(failure);
    }
  }

  private showCredentials(creds: ServiceAccountCreds): void {
    const data: NewCredentials = {
      entity: 'Access Key',
      accessKey: creds.accessKey ?? '',
      secretKey: creds.secretKey ?? '',
      url: creds.url ?? '',
    };
    this.dialog.open(CredentialsDialog, {
      data,
      width: '560px',
      disableClose: true,
    });
  }
}
