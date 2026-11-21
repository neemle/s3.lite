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
import { Injectable, inject } from '@angular/core';
import { ServiceAccounts } from '../../../api/models/service-accounts';
import { ServiceAccountService } from '../../../api/services/service-account.service';
import { UserService } from '../../../api/services/user.service';
import { listState } from '../../../shared/list-state';

export type AccessKeyRow = ServiceAccounts[number];

/** Access keys (service accounts) of one user; provided by the panel, one instance per visit. */
@Injectable()
export class UserAccountsStore {
  private readonly users = inject(UserService);
  private readonly accounts = inject(ServiceAccountService);
  private readonly state = listState<AccessKeyRow>();

  readonly items = this.state.items;
  readonly loading = this.state.loading;
  readonly error = this.state.error;

  load(user: string): Promise<void> {
    return this.state.load(async () => {
      const rows = await this.users.listAUserServiceAccounts({ name: user });
      return [...rows].sort((a, b) =>
        (a.accessKey ?? '').localeCompare(b.accessKey ?? ''),
      );
    });
  }

  /** One key goes through DELETE /service-accounts/{key}, several through the bulk call. */
  async remove(accessKeys: readonly string[]): Promise<void> {
    if (accessKeys.length === 1) {
      await this.accounts.deleteServiceAccount({ access_key: accessKeys[0] });
      return;
    }
    await this.accounts.deleteMultipleServiceAccounts({
      body: [...accessKeys],
    });
  }
}
