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
  signal,
  untracked,
} from '@angular/core';
import { FormsModule } from '@angular/forms';
import { MatButton } from '@angular/material/button';
import { MatDialog } from '@angular/material/dialog';
import { MatFormField, MatLabel } from '@angular/material/form-field';
import { MatIcon } from '@angular/material/icon';
import { MatInput } from '@angular/material/input';
import { MatSlideToggle } from '@angular/material/slide-toggle';
import { Router, RouterLink } from '@angular/router';
import { ServiceAccount } from '../../../../api/models/service-account';
import { ApiFailure, toApiFailure } from '../../../../core/http/api-failure';
import { NotificationService } from '../../../../core/layout/notification.service';
import { ErrorBanner } from '../../../../shared/error-banner/error-banner';
import { LoadingState } from '../../../../shared/loading-state/loading-state';
import { PageHeader } from '../../../../shared/page-header/page-header';
import { confirmAction } from '../../../../shared/confirm-dialog/confirm-dialog-opener';
import { AccessPermissions } from '../../common/access-permissions';
import { JsonEditor } from '../../common/json-editor/json-editor';
import { jsonError, prettyJson } from '../../common/json-text';
import { injectRouteParam } from '../../common/route-param';
import { AccessKeysStore } from '../access-keys.store';
import { fromLocalInput, toLocalInput } from '../expiry';

/** One access key: inline policy, expiry, status, name and description; save or delete. */
@Component({
  selector: 'app-access-key-details',
  imports: [
    ErrorBanner,
    FormsModule,
    JsonEditor,
    LoadingState,
    MatButton,
    MatFormField,
    MatIcon,
    MatInput,
    MatLabel,
    MatSlideToggle,
    PageHeader,
    RouterLink,
  ],
  templateUrl: './access-key-details.html',
  styleUrl: './access-key-details.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class AccessKeyDetails {
  private readonly store = inject(AccessKeysStore);
  protected readonly access = inject(AccessPermissions);
  private readonly dialog = inject(MatDialog);
  private readonly notify = inject(NotificationService);
  private readonly router = inject(Router);

  protected readonly accessKey = injectRouteParam('accessKey');
  protected readonly loading = signal(false);
  protected readonly saving = signal(false);
  protected readonly error = signal<ApiFailure | null>(null);
  protected readonly parentUser = signal('');
  protected readonly inherited = signal(false);
  protected readonly policy = signal('');
  protected readonly expiry = signal('');
  protected readonly name = signal('');
  protected readonly description = signal('');
  protected readonly enabled = signal(true);
  protected readonly canEdit = computed(() => this.access.canEditAccessKey());
  /** An empty policy is allowed here: the key then inherits its parent user's policies. */
  protected readonly valid = computed(
    () => this.policy().trim() === '' || jsonError(this.policy()) === null,
  );

  constructor() {
    effect(() => {
      const accessKey = this.accessKey();
      if (accessKey) {
        untracked(() => void this.load(accessKey));
      }
    });
  }

  protected async load(accessKey = this.accessKey()): Promise<void> {
    this.loading.set(true);
    this.error.set(null);
    try {
      this.fill(await this.store.get(accessKey));
    } catch (failure) {
      this.error.set(toApiFailure(failure));
    } finally {
      this.loading.set(false);
    }
  }

  protected async save(): Promise<void> {
    if (!this.valid() || this.saving()) {
      return;
    }
    this.saving.set(true);
    try {
      await this.store.update(this.accessKey(), {
        policy: this.policy(),
        expiry: fromLocalInput(this.expiry()),
        name: this.name().trim(),
        description: this.description().trim(),
        status: this.enabled() ? 'on' : 'off',
      });
      this.notify.info('Access key updated');
      await this.store.load();
    } catch (failure) {
      this.notify.error(failure);
    } finally {
      this.saving.set(false);
    }
  }

  protected async remove(): Promise<void> {
    const confirmed = await confirmAction(this.dialog, {
      title: 'Delete Access Key',
      message: `Are you sure you want to delete the access key ${this.accessKey()}?`,
    });
    if (!confirmed) {
      return;
    }
    try {
      await this.store.remove(this.accessKey());
      this.notify.info('Access key deleted');
      await this.router.navigate(['/access-keys']);
    } catch (failure) {
      this.notify.error(failure);
    }
  }

  private fill(account: ServiceAccount): void {
    this.parentUser.set(account.parentUser ?? '');
    this.inherited.set(account.impliedPolicy === true);
    this.policy.set(prettyJson(account.policy ?? ''));
    this.expiry.set(toLocalInput(account.expiration));
    this.name.set(account.name ?? '');
    this.description.set(account.description ?? '');
    this.enabled.set(account.accountStatus !== 'off');
  }
}
