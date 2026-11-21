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
import { Policy } from '../../../api/models/policy';
import { PolicyService } from '../../../api/services/policy.service';
import { listState } from '../../../shared/list-state';

/** Server state of the policy list (GET /policies and its mutations). */
@Injectable({ providedIn: 'root' })
export class PoliciesStore {
  private readonly api = inject(PolicyService);
  private readonly list = listState<Policy>();

  readonly policies = this.list.items;
  readonly loading = this.list.loading;
  readonly error = this.list.error;

  load(): Promise<void> {
    return this.list.load(async () => {
      const res = await this.api.listPolicies();
      return [...(res.policies ?? [])].sort((a, b) =>
        (a.name ?? '').localeCompare(b.name ?? ''),
      );
    });
  }

  /** Creates or replaces (the API updates by re-posting) a policy; rejects with the ApiFailure. */
  async save(name: string, policy: string): Promise<void> {
    await this.api.addPolicy({ body: { name, policy } });
  }

  /** Creates a policy and refreshes the list. */
  async add(name: string, policy: string): Promise<void> {
    await this.save(name, policy);
    await this.load();
  }

  async remove(name: string): Promise<void> {
    await this.api.removePolicy({ name });
    await this.load();
  }
}
