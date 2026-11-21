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
import {
  MAT_DIALOG_DATA,
  MatDialogActions,
  MatDialogClose,
  MatDialogContent,
  MatDialogRef,
  MatDialogTitle,
} from '@angular/material/dialog';
import { MatProgressBar } from '@angular/material/progress-bar';
import { UserServiceAccountItem } from '../../../../api/models/user-service-account-item';
import { UserServiceAccountSummary } from '../../../../api/models/user-service-account-summary';
import { NotificationService } from '../../../../core/layout/notification.service';
import { LoggedInUser } from '../../common/logged-in-user';
import { plural } from '../../common/names';

export interface UserDeleteData {
  readonly users: readonly string[];
  readonly checkAccounts: () => Promise<UserServiceAccountSummary>;
  readonly remove: () => Promise<void>;
}

/** Delete confirmation that warns about the access keys which go away with the users. */
@Component({
  selector: 'app-user-delete-dialog',
  imports: [
    MatButton,
    MatDialogActions,
    MatDialogClose,
    MatDialogContent,
    MatDialogTitle,
    MatProgressBar,
  ],
  templateUrl: './user-delete-dialog.html',
  styleUrl: './user-delete-dialog.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class UserDeleteDialog implements OnInit {
  protected readonly data = inject<UserDeleteData>(MAT_DIALOG_DATA);
  private readonly ref = inject(MatDialogRef<UserDeleteDialog, boolean>);
  private readonly notify = inject(NotificationService);
  private readonly loggedIn = inject(LoggedInUser);

  protected readonly checking = signal(true);
  protected readonly deleting = signal(false);
  protected readonly withKeys = signal<readonly UserServiceAccountItem[]>([]);
  protected readonly title = `Delete ${plural(this.data.users.length, 'User')}`;
  protected readonly blocked = computed(() =>
    this.data.users.find((u) => this.loggedIn.is(u)),
  );

  async ngOnInit(): Promise<void> {
    try {
      const summary = await this.data.checkAccounts();
      this.withKeys.set(summary.userServiceAccountList ?? []);
    } catch (failure) {
      this.notify.error(failure);
    } finally {
      this.checking.set(false);
    }
  }

  protected async confirm(): Promise<void> {
    this.deleting.set(true);
    try {
      await this.data.remove();
      this.ref.close(true);
    } catch (failure) {
      this.notify.error(failure);
      this.deleting.set(false);
    }
  }
}
