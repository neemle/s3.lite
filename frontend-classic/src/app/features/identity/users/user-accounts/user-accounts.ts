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
  input,
  signal,
} from '@angular/core';
import { MatButton, MatIconButton } from '@angular/material/button';
import { MatCheckbox } from '@angular/material/checkbox';
import { MatDialog } from '@angular/material/dialog';
import { MatIcon } from '@angular/material/icon';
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
import { NotificationService } from '../../../../core/layout/notification.service';
import { AccessKeyCreateDialog } from '../../../access/access-keys/access-key-create-dialog/access-key-create-dialog';
import {
  CredentialsDialog,
  NewCredentials,
} from '../../../access/common/credentials-dialog/credentials-dialog';
import { ServiceAccountCreds } from '../../../../api/models/service-account-creds';
import { ErrorBanner } from '../../../../shared/error-banner/error-banner';
import { LoadingState } from '../../../../shared/loading-state/loading-state';
import { confirmAction } from '../../common/confirm-dialog/confirm-opener';
import { plural } from '../../common/names';
import { IdentityPermissions } from '../../identity-permissions';
import { UserAccountsStore } from '../../state/user-accounts.store';

/** Access keys (service accounts) owned by one user: list, create link and delete. */
@Component({
  selector: 'app-user-accounts',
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
    MatRow,
    MatRowDef,
    MatTable,
    MatTooltip,
  ],
  providers: [UserAccountsStore],
  templateUrl: './user-accounts.html',
  styleUrl: './user-accounts.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class UserAccounts implements OnInit {
  readonly user = input.required<string>();
  readonly hasPolicy = input(false);

  protected readonly store = inject(UserAccountsStore);
  protected readonly permissions = inject(IdentityPermissions);
  private readonly dialog = inject(MatDialog);
  private readonly notify = inject(NotificationService);

  protected readonly columns = [
    'select',
    'accessKey',
    'name',
    'status',
    'expiration',
    'actions',
  ];
  protected readonly checked = signal<readonly string[]>([]);
  protected readonly none = computed(() => this.checked().length === 0);

  ngOnInit(): void {
    void this.store.load(this.user());
  }

  protected isChecked(key: string | undefined): boolean {
    return this.checked().includes(key ?? '');
  }

  protected toggle(key: string | undefined, on: boolean): void {
    const rest = this.checked().filter((k) => k !== key);
    this.checked.set(on && key ? [...rest, key] : rest);
  }

  /** Makes an access key for this user and shows its secret once. */
  protected create(): void {
    this.dialog
      .open<AccessKeyCreateDialog, { user: string }, ServiceAccountCreds>(
        AccessKeyCreateDialog,
        { width: '640px', disableClose: true, data: { user: this.user() } },
      )
      .afterClosed()
      .subscribe((creds) => {
        if (creds) {
          this.showCredentials(creds);
          void this.store.load(this.user());
        }
      });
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

  protected removeChecked(): Promise<void> {
    return this.remove(this.checked());
  }

  protected async remove(keys: readonly string[]): Promise<void> {
    const done = await confirmAction(this.dialog, {
      title: `Delete ${plural(keys.length, 'Access Key')}`,
      message: 'Are you sure you want to delete the following access keys?',
      items: keys,
      action: () => this.store.remove(keys),
    });
    if (done) {
      this.notify.info('Access Keys deleted successfully.');
      this.checked.set([]);
      await this.store.load(this.user());
    }
  }
}
