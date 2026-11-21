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
  effect,
  inject,
  linkedSignal,
  signal,
  untracked,
} from '@angular/core';
import { MatButton } from '@angular/material/button';
import { MatDialog } from '@angular/material/dialog';
import { MatIcon } from '@angular/material/icon';
import { MatTab, MatTabGroup } from '@angular/material/tabs';
import { Router, RouterLink } from '@angular/router';
import { NotificationService } from '../../../../core/layout/notification.service';
import { ErrorBanner } from '../../../../shared/error-banner/error-banner';
import { LoadingState } from '../../../../shared/loading-state/loading-state';
import { PageHeader } from '../../../../shared/page-header/page-header';
import { confirmAction } from '../../../../shared/confirm-dialog/confirm-dialog-opener';
import { AccessPermissions } from '../../common/access-permissions';
import { JsonEditor } from '../../common/json-editor/json-editor';
import { jsonError, prettyJson } from '../../common/json-text';
import { injectRouteParam } from '../../common/route-param';
import { PolicyDetailsStore } from '../policy-details.store';
import { PolicyMembers } from '../policy-members/policy-members';
import { PolicyStatements } from '../policy-statements/policy-statements';

/** One policy: statement summary, JSON editing, users and groups using it, delete. */
@Component({
  selector: 'app-policy-details',
  imports: [
    ErrorBanner,
    JsonEditor,
    LoadingState,
    MatButton,
    MatIcon,
    MatTab,
    MatTabGroup,
    PageHeader,
    PolicyMembers,
    PolicyStatements,
    RouterLink,
  ],
  providers: [PolicyDetailsStore],
  templateUrl: './policy-details.html',
  styleUrl: './policy-details.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class PolicyDetails {
  protected readonly store = inject(PolicyDetailsStore);
  protected readonly access = inject(AccessPermissions);
  private readonly dialog = inject(MatDialog);
  private readonly notify = inject(NotificationService);
  private readonly router = inject(Router);

  protected readonly name = injectRouteParam('policy');
  /** Editor text; restarts from the stored policy whenever it is (re)loaded. */
  protected readonly draft = linkedSignal(() =>
    prettyJson(this.store.policy()?.policy ?? ''),
  );
  protected readonly saving = signal(false);
  protected readonly canSave = computed(
    () =>
      this.access.canCreatePolicy() &&
      !this.saving() &&
      jsonError(this.draft()) === null &&
      this.draft() !== prettyJson(this.store.policy()?.policy ?? ''),
  );

  constructor() {
    effect(() => {
      const name = this.name();
      if (name) {
        untracked(() => void this.reload(name));
      }
    });
  }

  protected reload(name = this.name()): Promise<void> {
    return this.store.load(name, {
      policy: this.access.canViewPolicy(),
      users: this.access.canListUsers(),
      groups: this.access.canListGroups(),
    });
  }

  protected reset(): void {
    this.draft.set(prettyJson(this.store.policy()?.policy ?? ''));
  }

  protected async save(): Promise<void> {
    this.saving.set(true);
    try {
      await this.store.save(this.name(), this.draft());
      this.notify.info('Policy successfully updated');
    } catch (failure) {
      this.notify.error(failure);
    } finally {
      this.saving.set(false);
    }
  }

  protected async remove(): Promise<void> {
    const confirmed = await confirmAction(this.dialog, {
      title: 'Delete Policy',
      message: `Are you sure you want to delete the policy ${this.name()}?`,
    });
    if (!confirmed) {
      return;
    }
    try {
      await this.store.remove(this.name());
      this.notify.info(`Policy ${this.name()} deleted`);
      await this.router.navigate(['/policies']);
    } catch (failure) {
      this.notify.error(failure);
    }
  }
}
