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
import { MatButton } from '@angular/material/button';
import { MatDialog } from '@angular/material/dialog';
import { MatIcon } from '@angular/material/icon';
import { MatTooltip } from '@angular/material/tooltip';
import { Router } from '@angular/router';
import { NotificationService } from '../../../../core/layout/notification.service';
import { ErrorBanner } from '../../../../shared/error-banner/error-banner';
import { LoadingState } from '../../../../shared/loading-state/loading-state';
import { PageHeader } from '../../../../shared/page-header/page-header';
import { NameTable } from '../../common/name-table/name-table';
import { selectNames } from '../../common/selection-dialog/selection-opener';
import { IdentityPermissions } from '../../identity-permissions';
import { IdentityDirectory } from '../../state/identity-directory';
import { UserListStore } from '../../state/user-list.store';
import { openUserDelete } from '../user-delete-dialog/user-delete-opener';

/** `/identity/users`: searchable user list with bulk add-to-group and bulk delete. */
@Component({
  selector: 'app-user-list',
  imports: [
    ErrorBanner,
    LoadingState,
    MatButton,
    MatIcon,
    MatTooltip,
    NameTable,
    PageHeader,
  ],
  templateUrl: './user-list.html',
  styleUrl: './user-list.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class UserList implements OnInit {
  protected readonly store = inject(UserListStore);
  protected readonly permissions = inject(IdentityPermissions);
  private readonly directory = inject(IdentityDirectory);
  private readonly dialog = inject(MatDialog);
  private readonly router = inject(Router);
  private readonly notify = inject(NotificationService);

  protected readonly createHint =
    'Needs admin:CreateUser, ListUserPolicies, ListGroups and AttachUserOrGroupPolicy';
  protected readonly checked = signal<readonly string[]>([]);
  protected readonly none = computed(() => this.checked().length === 0);
  protected readonly selectable = computed(
    () => this.permissions.canAddToGroup() || this.permissions.canDeleteUser(),
  );

  ngOnInit(): void {
    if (this.permissions.canListUsers()) {
      void this.store.load();
    }
  }

  protected create(): void {
    void this.router.navigate(['/identity/users/add']);
  }

  protected async addToGroups(): Promise<void> {
    const users = this.checked();
    const saved = await selectNames(this.dialog, {
      title: 'Add Users to Group',
      subjectLabel: 'Selected Users',
      subject: users.join(', '),
      itemsLabel: 'Search groups',
      emptyText: 'No Groups Available',
      initial: [],
      minimum: 1,
      load: () => this.directory.groupNames(),
      save: (groups) => this.store.addToGroups(users, groups),
    });
    if (saved) {
      this.notify.info('The selected users were added to the groups');
      this.checked.set([]);
    }
  }

  protected async remove(): Promise<void> {
    const users = this.checked();
    if (await openUserDelete(this.dialog, this.store, users)) {
      this.notify.info(`Deleted ${users.length} user(s)`);
      this.checked.set([]);
    }
  }
}
