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
import { RouterLink } from '@angular/router';
import { NotificationService } from '../../../../core/layout/notification.service';
import { ErrorBanner } from '../../../../shared/error-banner/error-banner';
import { PageHeader } from '../../../../shared/page-header/page-header';
import { AccessPermissions } from '../../common/access-permissions';
import { AccountStore } from '../account.store';
import { passwordError } from './password-rules';

/** Own account: who is signed in, change of the own password, link to the access keys. */
@Component({
  selector: 'app-account-page',
  imports: [
    ErrorBanner,
    FormsModule,
    MatButton,
    MatFormField,
    MatIcon,
    MatInput,
    MatLabel,
    PageHeader,
    RouterLink,
  ],
  templateUrl: './account-page.html',
  styleUrl: './account-page.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class AccountPage {
  private readonly store = inject(AccountStore);
  private readonly notify = inject(NotificationService);
  protected readonly access = inject(AccessPermissions);

  protected readonly user = this.store.userName();
  protected readonly current = signal('');
  protected readonly replacement = signal('');
  protected readonly confirmation = signal('');
  protected readonly saving = signal(false);
  protected readonly problem = computed(() =>
    passwordError(this.replacement(), this.confirmation()),
  );
  protected readonly canSubmit = computed(
    () =>
      this.access.canChangePassword() &&
      this.current() !== '' &&
      this.replacement() !== '' &&
      this.problem() === null &&
      !this.saving(),
  );

  protected async change(): Promise<void> {
    if (!this.canSubmit()) {
      return;
    }
    this.saving.set(true);
    try {
      await this.store.changePassword(this.current(), this.replacement());
      this.notify.info('Successfully updated the password.');
    } catch (failure) {
      this.notify.error(failure);
    } finally {
      this.current.set('');
      this.replacement.set('');
      this.confirmation.set('');
      this.saving.set(false);
    }
  }
}
