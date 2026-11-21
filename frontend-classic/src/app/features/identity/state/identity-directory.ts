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
import { GroupService } from '../../../api/services/group.service';
import { PolicyService } from '../../../api/services/policy.service';
import { UserService } from '../../../api/services/user.service';
import { sortNames } from '../common/names';

/** Name lists used by the pickers (users, groups, policies); fetched on demand, never cached. */
@Injectable({ providedIn: 'root' })
export class IdentityDirectory {
  private readonly users = inject(UserService);
  private readonly groups = inject(GroupService);
  private readonly policies = inject(PolicyService);

  async userNames(): Promise<readonly string[]> {
    const response = await this.users.listUsers();
    return sortNames((response.users ?? []).map((u) => u.accessKey ?? ''));
  }

  async groupNames(): Promise<readonly string[]> {
    const response = await this.groups.listGroups();
    return sortNames(response.groups ?? []);
  }

  async policyNames(): Promise<readonly string[]> {
    const response = await this.policies.listPolicies();
    return sortNames((response.policies ?? []).map((p) => p.name ?? ''));
  }
}
