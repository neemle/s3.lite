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
  inject,
  signal,
} from '@angular/core';
import { DatePipe } from '@angular/common';
import { FormsModule } from '@angular/forms';
import { MatButton } from '@angular/material/button';
import { MatFormField, MatLabel } from '@angular/material/form-field';
import { MatIcon } from '@angular/material/icon';
import { MatInput } from '@angular/material/input';
import { MatTableModule } from '@angular/material/table';
import { RouterLink } from '@angular/router';
import { ErrorBanner } from '../../../../shared/error-banner/error-banner';
import { LoadingState } from '../../../../shared/loading-state/loading-state';
import { PageHeader } from '../../../../shared/page-header/page-header';
import { ADMIN_SCOPES } from '../../common/admin-scopes';
import { kmsCan } from '../../common/kms-access';
import { KmsKeysStore } from '../kms-keys.store';

/** KMS keys: list with a glob filter and a link to the create form. */
@Component({
  selector: 'app-kms-keys-page',
  imports: [
    DatePipe,
    ErrorBanner,
    FormsModule,
    LoadingState,
    MatButton,
    MatFormField,
    MatIcon,
    MatInput,
    MatLabel,
    MatTableModule,
    PageHeader,
    RouterLink,
  ],
  providers: [KmsKeysStore],
  templateUrl: './kms-keys-page.html',
  styleUrl: './kms-keys-page.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class KmsKeysPage {
  protected readonly store = inject(KmsKeysStore);
  protected readonly canList = kmsCan(ADMIN_SCOPES.kmsListKeys);
  protected readonly canCreate = kmsCan(ADMIN_SCOPES.kmsCreateKey);
  protected readonly pattern = signal('');
  protected readonly columns = ['name', 'createdBy', 'createdAt'];

  constructor() {
    this.search();
  }

  protected search(): void {
    if (this.canList()) {
      void this.store.load(this.pattern());
    }
  }
}
