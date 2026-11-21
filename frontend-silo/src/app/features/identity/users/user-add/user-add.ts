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
  inject,
  signal,
} from '@angular/core';
import { FormsModule } from '@angular/forms';
import { MatButton } from '@angular/material/button';
import { MatFormField, MatHint, MatLabel } from '@angular/material/form-field';
import { MatIcon } from '@angular/material/icon';
import { MatInput } from '@angular/material/input';
import { MatProgressBar } from '@angular/material/progress-bar';
import { Router, RouterLink } from '@angular/router';
import { NotificationService } from '../../../../core/layout/notification.service';
import { ErrorBanner } from '../../../../shared/error-banner/error-banner';
import { PageHeader } from '../../../../shared/page-header/page-header';
import { PickerList } from '../../common/picker-list/picker-list';
import { IdentityPermissions } from '../../identity-permissions';
import { IdentityDirectory } from '../../state/identity-directory';
import { UserListStore } from '../../state/user-list.store';
import { MIN_PASSWORD_LENGTH } from '../change-password-dialog/change-password-dialog';

/** `/identity/users/add`: create a user with initial groups and policies. */
@Component({
  selector: 'app-user-add',
  imports: [
    ErrorBanner,
    FormsModule,
    MatButton,
    MatFormField,
    MatHint,
    MatIcon,
    MatInput,
    MatLabel,
    MatProgressBar,
    PageHeader,
    PickerList,
    RouterLink,
  ],
  templateUrl: './user-add.html',
  styleUrl: './user-add.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class UserAdd {
  protected readonly permissions = inject(IdentityPermissions);
  private readonly directory = inject(IdentityDirectory);
  private readonly store = inject(UserListStore);
  private readonly router = inject(Router);
  private readonly notify = inject(NotificationService);

  protected readonly loadGroups = () => this.directory.groupNames();
  protected readonly loadPolicies = () => this.directory.policyNames();
  protected readonly accessKey = signal('');
  protected readonly secretKey = signal('');
  protected readonly groups = signal<readonly string[]>([]);
  protected readonly policies = signal<readonly string[]>([]);
  protected readonly saving = signal(false);
  protected readonly valid = computed(
    () =>
      this.accessKey().trim() !== '' &&
      this.secretKey().length >= MIN_PASSWORD_LENGTH,
  );

  protected clear(): void {
    this.accessKey.set('');
    this.secretKey.set('');
    this.groups.set([]);
    this.policies.set([]);
  }

  protected async save(): Promise<void> {
    if (!this.valid() || this.saving()) {
      return;
    }
    this.saving.set(true);
    try {
      await this.store.add({
        accessKey: this.accessKey().trim(),
        secretKey: this.secretKey(),
        groups: [...this.groups()],
        policies: [...this.policies()],
      });
      this.notify.info(`User ${this.accessKey().trim()} created`);
      await this.router.navigate(['/identity/users']);
    } catch (failure) {
      this.notify.error(failure);
      this.saving.set(false);
    }
  }
}
