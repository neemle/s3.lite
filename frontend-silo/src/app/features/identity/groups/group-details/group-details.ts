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
  effect,
  inject,
  input,
  untracked,
} from '@angular/core';
import { MatButton, MatIconButton } from '@angular/material/button';
import { MatDialog } from '@angular/material/dialog';
import { MatIcon } from '@angular/material/icon';
import { MatSlideToggle } from '@angular/material/slide-toggle';
import { MatTab, MatTabContent, MatTabGroup } from '@angular/material/tabs';
import { MatTooltip } from '@angular/material/tooltip';
import { Router, RouterLink } from '@angular/router';
import { NotificationService } from '../../../../core/layout/notification.service';
import { ErrorBanner } from '../../../../shared/error-banner/error-banner';
import { PageHeader } from '../../../../shared/page-header/page-header';
import { confirmAction } from '../../common/confirm-dialog/confirm-opener';
import { NameTable } from '../../common/name-table/name-table';
import { selectNames } from '../../common/selection-dialog/selection-opener';
import { IdentityPermissions } from '../../identity-permissions';
import { GroupDetailStore } from '../../state/group-detail.store';
import { IdentityDirectory } from '../../state/identity-directory';

/** `/identity/groups/:group`: status, members and policies of one group. */
@Component({
  selector: 'app-group-details',
  imports: [
    ErrorBanner,
    MatButton,
    MatIcon,
    MatIconButton,
    MatSlideToggle,
    MatTab,
    MatTabContent,
    MatTabGroup,
    MatTooltip,
    NameTable,
    PageHeader,
    RouterLink,
  ],
  providers: [GroupDetailStore],
  templateUrl: './group-details.html',
  styleUrl: './group-details.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class GroupDetails {
  /** The `:group` route parameter (component input binding). */
  readonly group = input.required<string>();

  protected readonly store = inject(GroupDetailStore);
  protected readonly permissions = inject(IdentityPermissions);
  private readonly directory = inject(IdentityDirectory);
  private readonly dialog = inject(MatDialog);
  private readonly router = inject(Router);
  private readonly notify = inject(NotificationService);

  constructor() {
    effect(() => {
      const name = this.group();
      untracked(() => {
        if (this.permissions.canGetGroup()) {
          void this.store.load(name);
        }
      });
    });
  }

  protected async toggle(enabled: boolean): Promise<void> {
    try {
      await this.store.setEnabled(this.group(), enabled);
    } catch (failure) {
      this.notify.error(failure);
      void this.store.load(this.group());
    }
  }

  protected async editMembers(): Promise<void> {
    const name = this.group();
    await selectNames(this.dialog, {
      title: this.store.members().length > 0 ? 'Edit Members' : 'Add Members',
      subjectLabel: 'Selected Group',
      subject: name,
      itemsLabel: 'Search users',
      emptyText: 'No Users Available',
      initial: this.store.members(),
      minimum: 0,
      load: () => this.directory.userNames(),
      save: (members) => this.store.setMembers(name, members),
    });
  }

  protected async editPolicies(): Promise<void> {
    const name = this.group();
    await selectNames(this.dialog, {
      title: 'Set Policies',
      subjectLabel: 'Selected Group',
      subject: name,
      itemsLabel: 'Search policies',
      emptyText: 'No Policies Available',
      initial: this.store.policies(),
      minimum: 0,
      load: () => this.directory.policyNames(),
      save: (policies) => this.store.setPolicies(name, policies),
    });
  }

  protected async remove(): Promise<void> {
    const name = this.group();
    const done = await confirmAction(this.dialog, {
      title: 'Delete Group',
      message: 'Are you sure you want to delete the following group?',
      items: [name],
      action: () => this.store.remove(name),
    });
    if (done) {
      this.notify.info(`Group ${name} deleted`);
      await this.router.navigate(['/identity/groups']);
    }
  }
}
