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
import {
  MatError,
  MatFormField,
  MatHint,
  MatLabel,
} from '@angular/material/form-field';
import { MatIcon } from '@angular/material/icon';
import { MatInput } from '@angular/material/input';
import { Router, RouterLink } from '@angular/router';
import { NotificationService } from '../../../../core/layout/notification.service';
import { ErrorBanner } from '../../../../shared/error-banner/error-banner';
import { PageHeader } from '../../../../shared/page-header/page-header';
import { ADMIN_SCOPES } from '../../common/admin-scopes';
import { kmsCan } from '../../common/kms-access';
import { KmsKeysStore } from '../kms-keys.store';

/** Create a cryptographic key in the connected KMS. */
@Component({
  selector: 'app-kms-add-key-page',
  imports: [
    ErrorBanner,
    FormsModule,
    MatButton,
    MatError,
    MatFormField,
    MatHint,
    MatIcon,
    MatInput,
    MatLabel,
    PageHeader,
    RouterLink,
  ],
  providers: [KmsKeysStore],
  templateUrl: './kms-add-key-page.html',
  styleUrl: './kms-add-key-page.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class KmsAddKeyPage {
  private readonly store = inject(KmsKeysStore);
  private readonly notify = inject(NotificationService);
  private readonly router = inject(Router);

  protected readonly canCreate = kmsCan(ADMIN_SCOPES.kmsCreateKey);
  protected readonly name = signal('');
  protected readonly saving = signal(false);
  protected readonly hasSpace = computed(() => this.name().includes(' '));
  protected readonly valid = computed(
    () => this.name().trim() !== '' && !this.hasSpace(),
  );

  protected async save(): Promise<void> {
    if (!this.valid() || this.saving() || !this.canCreate()) {
      return;
    }
    this.saving.set(true);
    try {
      await this.store.create(this.name());
      this.notify.info(`Key ${this.name()} created`);
      await this.router.navigateByUrl('/kms/keys');
    } catch (failure) {
      this.notify.error(failure);
      this.saving.set(false);
    }
  }
}
