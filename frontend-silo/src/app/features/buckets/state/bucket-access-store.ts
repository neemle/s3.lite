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
import { AccessRule } from '../../../api/models/access-rule';
import { Policy } from '../../../api/models/policy';
import { BucketService } from '../../../api/services/bucket.service';
import { toApiFailure } from '../../../core/http/api-failure';

/** Server state of the bucket Access tab: policies, users and anonymous prefix rules. */
@Injectable()
export class BucketAccessStore {
  private readonly api = inject(BucketService);
  private readonly policiesState = signal<readonly Policy[]>([]);
  private readonly usersState = signal<readonly string[]>([]);
  private readonly rulesState = signal<readonly AccessRule[]>([]);
  private readonly loadingState = signal(false);
  private readonly errorState = signal<string | null>(null);

  readonly policies = this.policiesState.asReadonly();
  readonly users = this.usersState.asReadonly();
  readonly rules = this.rulesState.asReadonly();
  readonly loading = this.loadingState.asReadonly();
  readonly error = this.errorState.asReadonly();

  /** Policies and users need admin rights, rules need bucket-policy rights: each may be refused. */
  async load(bucket: string): Promise<void> {
    this.loadingState.set(true);
    this.errorState.set(null);
    const [policies, users, rules] = await Promise.allSettled([
      this.api.listPoliciesWithBucket({ bucket }),
      this.api.listUsersWithAccessToBucket({ bucket }),
      this.api.listAccessRulesWithBucket({ bucket }),
    ]);
    this.policiesState.set(
      policies.status === 'fulfilled' ? (policies.value.policies ?? []) : [],
    );
    this.usersState.set(
      users.status === 'fulfilled' ? (users.value ?? []) : [],
    );
    this.rulesState.set(
      rules.status === 'fulfilled' ? (rules.value.accessRules ?? []) : [],
    );
    this.errorState.set(this.firstFailure([policies, users, rules]));
    this.loadingState.set(false);
  }

  async setRule(bucket: string, prefix: string, access: string): Promise<void> {
    await this.api.setAccessRuleWithBucket({
      bucket,
      body: { prefix, access },
    });
    await this.load(bucket);
  }

  async deleteRule(bucket: string, prefix: string): Promise<void> {
    await this.api.deleteAccessRuleWithBucket({ bucket, body: { prefix } });
    await this.load(bucket);
  }

  /** A partial failure is just a section the user may not see; only report when everything failed. */
  private firstFailure(
    results: readonly PromiseSettledResult<unknown>[],
  ): string | null {
    const failed = results.filter(
      (r): r is PromiseRejectedResult => r.status === 'rejected',
    );
    return failed.length === results.length
      ? toApiFailure(failed[0]?.reason).message
      : null;
  }
}
