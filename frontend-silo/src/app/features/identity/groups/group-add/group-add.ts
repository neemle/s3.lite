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
import { MatFormField, MatLabel } from '@angular/material/form-field';
import { MatIcon } from '@angular/material/icon';
import { MatInput } from '@angular/material/input';
import { MatProgressBar } from '@angular/material/progress-bar';
import { Router, RouterLink } from '@angular/router';
import { NotificationService } from '../../../../core/layout/notification.service';
import { ErrorBanner } from '../../../../shared/error-banner/error-banner';
import { PageHeader } from '../../../../shared/page-header/page-header';
import { PickerList } from '../../common/picker-list/picker-list';
import { IdentityPermissions } from '../../identity-permissions';
import { GroupListStore } from '../../state/group-list.store';
import { IdentityDirectory } from '../../state/identity-directory';

/** `/identity/groups/add`: create a group with its initial members. */
@Component({
  selector: 'app-group-add',
  imports: [
    ErrorBanner,
    FormsModule,
    MatButton,
    MatFormField,
    MatIcon,
    MatInput,
    MatLabel,
    MatProgressBar,
    PageHeader,
    PickerList,
    RouterLink,
  ],
  templateUrl: './group-add.html',
  styleUrl: './group-add.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class GroupAdd {
  protected readonly permissions = inject(IdentityPermissions);
  private readonly directory = inject(IdentityDirectory);
  private readonly store = inject(GroupListStore);
  private readonly router = inject(Router);
  private readonly notify = inject(NotificationService);

  protected readonly loadUsers = () => this.directory.userNames();
  protected readonly name = signal('');
  protected readonly members = signal<readonly string[]>([]);
  protected readonly saving = signal(false);
  protected readonly valid = computed(() => this.name().trim() !== '');

  protected clear(): void {
    this.name.set('');
    this.members.set([]);
  }

  protected async save(): Promise<void> {
    if (!this.valid() || this.saving()) {
      return;
    }
    this.saving.set(true);
    try {
      await this.store.add(this.name().trim(), this.members());
      this.notify.info(`Group ${this.name().trim()} created`);
      await this.router.navigate(['/identity/groups']);
    } catch (failure) {
      this.notify.error(failure);
      this.saving.set(false);
    }
  }
}
