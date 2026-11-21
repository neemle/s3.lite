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
import { AccessRule } from '../../../api/models/access-rule';
import { BucketService } from '../../../api/services/bucket.service';
import { listState } from '../../../shared/list-state';

export const ACCESS_LEVELS = ['readonly', 'writeonly', 'readwrite'] as const;

export type AccessLevel = (typeof ACCESS_LEVELS)[number];

/** Server state of the anonymous (unauthenticated) access rules of a bucket. */
@Injectable()
export class AccessRulesStore {
  private readonly buckets = inject(BucketService);
  private readonly list = listState<AccessRule>();

  readonly rules = this.list.items;
  readonly loading = this.list.loading;
  readonly error = this.list.error;

  load(bucket: string): Promise<void> {
    return this.list.load(async () => {
      const res = await this.buckets.listAccessRulesWithBucket({ bucket });
      return res.accessRules ?? [];
    });
  }

  async save(
    bucket: string,
    prefix: string,
    access: AccessLevel,
  ): Promise<void> {
    await this.buckets.setAccessRuleWithBucket({
      bucket,
      body: { prefix, access },
    });
    await this.load(bucket);
  }

  async remove(bucket: string, prefix: string): Promise<void> {
    await this.buckets.deleteAccessRuleWithBucket({
      bucket,
      body: { prefix },
    });
    await this.load(bucket);
  }
}
