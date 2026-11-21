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
import { BucketService } from '../../../api/services/bucket.service';
import { listState } from '../../../shared/list-state';

/** Server state of the policies and users that can access a bucket. */
@Injectable()
export class AccessAuditStore {
  private readonly buckets = inject(BucketService);
  private readonly policyList = listState<Policy>();
  private readonly userList = listState<string>();

  readonly policies = this.policyList.items;
  readonly policiesLoading = this.policyList.loading;
  readonly policiesError = this.policyList.error;
  readonly users = this.userList.items;
  readonly usersLoading = this.userList.loading;
  readonly usersError = this.userList.error;

  loadPolicies(bucket: string): Promise<void> {
    return this.policyList.load(async () => {
      const res = await this.buckets.listPoliciesWithBucket({ bucket });
      return res.policies ?? [];
    });
  }

  loadUsers(bucket: string): Promise<void> {
    return this.userList.load(async () => {
      const users = await this.buckets.listUsersWithAccessToBucket({ bucket });
      return users ?? [];
    });
  }
}
