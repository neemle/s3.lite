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
import { GroupService } from '../../../api/services/group.service';
import { PolicyService } from '../../../api/services/policy.service';
import { toApiFailure } from '../../../core/http/api-failure';
import { sortNames } from '../common/names';

/** Server state of the group list (GET /groups and its mutations). */
@Injectable({ providedIn: 'root' })
export class GroupListStore {
  private readonly api = inject(GroupService);
  private readonly policyApi = inject(PolicyService);
  private readonly groupsState = signal<readonly string[]>([]);
  private readonly loadingState = signal(false);
  private readonly errorState = signal<string | null>(null);

  readonly loading = this.loadingState.asReadonly();
  readonly error = this.errorState.asReadonly();
  readonly names = computed(() => sortNames(this.groupsState()));

  async load(): Promise<void> {
    this.loadingState.set(true);
    this.errorState.set(null);
    try {
      const response = await this.api.listGroups();
      this.groupsState.set(response.groups ?? []);
    } catch (error) {
      this.errorState.set(toApiFailure(error).message);
    } finally {
      this.loadingState.set(false);
    }
  }

  /** Creates the group with its initial members; rejects with the ApiFailure. */
  async add(group: string, members: readonly string[]): Promise<void> {
    await this.api.addGroup({ body: { group, members: [...members] } });
  }

  /** Deletes the groups one by one, then refreshes; rejects with the first failure. */
  async remove(names: readonly string[]): Promise<void> {
    try {
      for (const name of names) {
        await this.api.removeGroup({ name });
      }
    } finally {
      await this.load();
    }
  }

  /** Sets the same policies on every group (PUT /set-policy-multi). */
  async setPolicies(
    groups: readonly string[],
    policies: readonly string[],
  ): Promise<void> {
    await this.policyApi.setPolicyMultiple({
      body: { name: [...policies], groups: [...groups] },
    });
  }
}
