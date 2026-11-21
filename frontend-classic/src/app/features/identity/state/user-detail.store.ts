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
import { User } from '../../../api/models/user';
import { AccountService } from '../../../api/services/account.service';
import { PolicyService } from '../../../api/services/policy.service';
import { UserService } from '../../../api/services/user.service';
import { toApiFailure } from '../../../core/http/api-failure';
import { sortNames } from '../common/names';

const ENABLED = 'enabled';

/** Server state of one user; provided by the details page, one instance per visit. */
@Injectable()
export class UserDetailStore {
  private readonly api = inject(UserService);
  private readonly policyApi = inject(PolicyService);
  private readonly accountApi = inject(AccountService);
  private readonly userState = signal<User | null>(null);
  private readonly loadingState = signal(false);
  private readonly errorState = signal<string | null>(null);
  private generation = 0;

  readonly user = this.userState.asReadonly();
  readonly loading = this.loadingState.asReadonly();
  readonly error = this.errorState.asReadonly();
  readonly enabled = computed(() => this.userState()?.status === ENABLED);
  readonly groups = computed(() => sortNames(this.userState()?.memberOf ?? []));
  readonly policies = computed(() => sortNames(this.userState()?.policy ?? []));
  readonly hasPolicy = computed(() => this.userState()?.hasPolicy === true);

  async load(name: string): Promise<void> {
    const mine = ++this.generation;
    this.loadingState.set(true);
    this.errorState.set(null);
    try {
      const user = await this.api.getUserInfo({ name });
      if (mine === this.generation) {
        this.userState.set(user);
      }
    } catch (error) {
      if (mine === this.generation) {
        this.userState.set(null);
        this.errorState.set(toApiFailure(error).message);
      }
    } finally {
      if (mine === this.generation) {
        this.loadingState.set(false);
      }
    }
  }

  async setEnabled(name: string, enabled: boolean): Promise<void> {
    await this.update(name, enabled, this.groups());
  }

  async setGroups(name: string, groups: readonly string[]): Promise<void> {
    await this.update(name, this.enabled(), groups);
  }

  /** Replaces the policies of the user; an empty list clears them. */
  async setPolicies(name: string, policies: readonly string[]): Promise<void> {
    await this.policyApi.setPolicy({
      body: { entityName: name, entityType: 'user', name: [...policies] },
    });
    await this.load(name);
  }

  async changePassword(name: string, secretKey: string): Promise<void> {
    await this.accountApi.changeUserPassword({
      body: { selectedUser: name, newSecretKey: secretKey },
    });
  }

  private async update(
    name: string,
    enabled: boolean,
    groups: readonly string[],
  ): Promise<void> {
    const status = enabled ? ENABLED : 'disabled';
    await this.api.updateUserInfo({
      name,
      body: { status, groups: [...groups] },
    });
    await this.load(name);
  }
}
