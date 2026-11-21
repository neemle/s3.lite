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
import { Injectable, inject, signal } from '@angular/core';
import { Policy } from '../../../api/models/policy';
import { PolicyService } from '../../../api/services/policy.service';
import { ApiFailure, toApiFailure } from '../../../core/http/api-failure';
import { listState } from '../../../shared/list-state';

/** What the page may fetch, decided by the caller's permissions. */
export interface PolicyScope {
  readonly policy: boolean;
  readonly users: boolean;
  readonly groups: boolean;
}

/** Server state of one policy page: the document and the users and groups it is attached to. */
@Injectable()
export class PolicyDetailsStore {
  private readonly api = inject(PolicyService);
  private readonly userList = listState<string>();
  private readonly groupList = listState<string>();
  private readonly policyState = signal<Policy | null>(null);
  private readonly loadingState = signal(false);
  private readonly errorState = signal<ApiFailure | null>(null);

  readonly policy = this.policyState.asReadonly();
  readonly loading = this.loadingState.asReadonly();
  readonly error = this.errorState.asReadonly();
  readonly users = this.userList.items;
  readonly groups = this.groupList.items;
  readonly usersError = this.userList.error;
  readonly groupsError = this.groupList.error;

  async load(name: string, scope: PolicyScope): Promise<void> {
    this.loadingState.set(true);
    this.errorState.set(null);
    this.policyState.set(null);
    const members = [
      scope.users ? this.loadUsers(name) : this.userList.load(async () => []),
      scope.groups
        ? this.loadGroups(name)
        : this.groupList.load(async () => []),
    ];
    try {
      this.policyState.set(
        scope.policy ? await this.api.policyInfo({ name }) : null,
      );
    } catch (failure) {
      this.errorState.set(toApiFailure(failure));
    }
    await Promise.all(members);
    this.loadingState.set(false);
  }

  async save(name: string, policy: string): Promise<void> {
    await this.api.addPolicy({ body: { name, policy } });
    this.policyState.set({ name, policy });
  }

  async remove(name: string): Promise<void> {
    await this.api.removePolicy({ name });
  }

  private loadUsers(name: string): Promise<void> {
    return this.userList.load(
      async () => (await this.api.listUsersForPolicy({ policy: name })) ?? [],
    );
  }

  private loadGroups(name: string): Promise<void> {
    return this.groupList.load(
      async () => (await this.api.listGroupsForPolicy({ policy: name })) ?? [],
    );
  }
}
