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
import { ServiceAccount } from '../../../api/models/service-account';
import { ServiceAccountCreds } from '../../../api/models/service-account-creds';
import { ServiceAccountRequestCreds } from '../../../api/models/service-account-request-creds';
import { ServiceAccounts } from '../../../api/models/service-accounts';
import { UpdateServiceAccountRequest } from '../../../api/models/update-service-account-request';
import { PolicyService } from '../../../api/services/policy.service';
import { ServiceAccountService } from '../../../api/services/service-account.service';
import { UserService } from '../../../api/services/user.service';
import { listState } from '../../../shared/list-state';

export type AccessKeyRow = ServiceAccounts[number];

function byKey(a: AccessKeyRow, b: AccessKeyRow): number {
  return (a.accessKey ?? '').localeCompare(b.accessKey ?? '');
}

/** Server state of the signed-in user's access keys (service accounts) and their mutations. */
@Injectable({ providedIn: 'root' })
export class AccessKeysStore {
  private readonly accounts = inject(ServiceAccountService);
  private readonly policies = inject(PolicyService);
  private readonly users = inject(UserService);
  private readonly list = listState<AccessKeyRow>();

  readonly keys = this.list.items;
  readonly loading = this.list.loading;
  readonly error = this.list.error;

  load(): Promise<void> {
    return this.list.load(async () => {
      const keys = await this.accounts.listUserServiceAccounts();
      return [...(keys ?? [])].sort(byKey);
    });
  }

  /** Creates the key, for the signed-in user or for the named one; the returned secret is not retrievable afterwards. */
  async create(
    body: ServiceAccountRequestCreds,
    user?: string,
  ): Promise<ServiceAccountCreds> {
    if (user) {
      return this.users.createServiceAccountCredentials({ name: user, body });
    }
    const creds = await this.accounts.createServiceAccountCreds({ body });
    await this.load();
    return creds;
  }

  get(accessKey: string): Promise<ServiceAccount> {
    return this.accounts.getServiceAccount({ access_key: accessKey });
  }

  update(accessKey: string, body: UpdateServiceAccountRequest): Promise<void> {
    return this.accounts.updateServiceAccount({ access_key: accessKey, body });
  }

  async remove(accessKey: string): Promise<void> {
    await this.accounts.deleteServiceAccount({ access_key: accessKey });
    await this.load();
  }

  async removeMany(accessKeys: readonly string[]): Promise<void> {
    await this.accounts.deleteMultipleServiceAccounts({
      body: [...accessKeys],
    });
    await this.load();
  }

  /** Effective policy JSON of the signed-in user, or of the named one (starting point of a restriction). */
  async userPolicy(user?: string): Promise<string> {
    if (user) {
      return (await this.policies.getSaUserPolicy({ name: user })).policy ?? '';
    }
    return this.policies.getUserPolicy();
  }
}
