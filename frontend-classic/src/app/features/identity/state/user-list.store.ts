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
import { Injectable, computed, inject, signal } from '@angular/core';
import { AddUserRequest } from '../../../api/models/add-user-request';
import { User } from '../../../api/models/user';
import { UserServiceAccountSummary } from '../../../api/models/user-service-account-summary';
import { UserService } from '../../../api/services/user.service';
import { toApiFailure } from '../../../core/http/api-failure';
import { sortNames } from '../common/names';

/** Server state of the user list (GET /users and its mutations). */
@Injectable({ providedIn: 'root' })
export class UserListStore {
  private readonly api = inject(UserService);
  private readonly usersState = signal<readonly User[]>([]);
  private readonly loadingState = signal(false);
  private readonly errorState = signal<string | null>(null);

  readonly users = this.usersState.asReadonly();
  readonly loading = this.loadingState.asReadonly();
  readonly error = this.errorState.asReadonly();
  readonly names = computed(() =>
    sortNames(this.usersState().map((u) => u.accessKey ?? '')),
  );

  async load(): Promise<void> {
    this.loadingState.set(true);
    this.errorState.set(null);
    try {
      const response = await this.api.listUsers();
      this.usersState.set(response.users ?? []);
    } catch (error) {
      this.errorState.set(toApiFailure(error).message);
    } finally {
      this.loadingState.set(false);
    }
  }

  /** Creates the user; rejects with the ApiFailure. */
  async add(body: AddUserRequest): Promise<void> {
    await this.api.addUser({ body });
  }

  /** Access keys that would be deleted together with the given users. */
  accountsOf(names: readonly string[]): Promise<UserServiceAccountSummary> {
    return this.api.checkUserServiceAccounts({ body: [...names] });
  }

  /** Deletes the users one by one, then refreshes; rejects with the first failure. */
  async remove(names: readonly string[]): Promise<void> {
    try {
      for (const name of names) {
        await this.api.removeUser({ name });
      }
    } finally {
      await this.load();
    }
  }

  /** Adds every user to every group (PUT /users-groups-bulk). */
  async addToGroups(
    users: readonly string[],
    groups: readonly string[],
  ): Promise<void> {
    await this.api.bulkUpdateUsersGroups({
      body: { users: [...users], groups: [...groups] },
    });
  }
}
