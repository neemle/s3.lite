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
import { BucketReplicationRule } from '../../../api/models/bucket-replication-rule';
import { MultiBucketReplicationEdit } from '../../../api/models/multi-bucket-replication-edit';
import { BucketService } from '../../../api/services/bucket.service';
import { listState } from '../../../shared/list-state';
import {
  ReplicationForm,
  toMultiBucketReplication,
} from './replication-request';

/** Server state of the replication rules of one bucket (one instance per replication tab). */
@Injectable()
export class ReplicationStore {
  private readonly buckets = inject(BucketService);
  private readonly list = listState<BucketReplicationRule>();

  readonly rules = this.list.items;
  readonly loading = this.list.loading;
  readonly error = this.list.error;

  load(bucket: string): Promise<void> {
    return this.list.load(async () => {
      const res = await this.buckets.getBucketReplication({
        bucket_name: bucket,
      });
      const rules = [...(res.rules ?? [])];
      return rules.sort((a, b) => (a.priority ?? 0) - (b.priority ?? 0));
    });
  }

  getRule(bucket: string, ruleId: string): Promise<BucketReplicationRule> {
    return this.buckets.getBucketReplicationRule({
      bucket_name: bucket,
      rule_id: ruleId,
    });
  }

  /** Creates the remote target and the rule; reports a per-bucket failure as an Error. */
  async add(bucket: string, form: ReplicationForm): Promise<void> {
    const res = await this.buckets.setMultiBucketReplication({
      body: toMultiBucketReplication(bucket, form),
    });
    const states = res.replicationState ?? [];
    if (states.length === 0) {
      throw new Error('No changes applied');
    }
    const failed = states.find((s) => s.errorString);
    if (failed) {
      throw new Error(`There was an error: ${failed.errorString}`);
    }
    await this.load(bucket);
  }

  async update(
    bucket: string,
    ruleId: string,
    edit: MultiBucketReplicationEdit,
  ): Promise<void> {
    await this.buckets.updateMultiBucketReplication({
      bucket_name: bucket,
      rule_id: ruleId,
      body: edit,
    });
    await this.load(bucket);
  }

  /** Deleting the last remaining rule removes the whole replication configuration. */
  async remove(bucket: string, ruleId: string): Promise<void> {
    if (this.rules().length === 1) {
      await this.removeAll(bucket);
      return;
    }
    await this.buckets.deleteBucketReplicationRule({
      bucket_name: bucket,
      rule_id: ruleId,
    });
    await this.load(bucket);
  }

  async removeSelected(
    bucket: string,
    ruleIds: readonly string[],
  ): Promise<void> {
    if (ruleIds.length === this.rules().length) {
      await this.removeAll(bucket);
      return;
    }
    await this.buckets.deleteSelectedReplicationRules({
      bucket_name: bucket,
      body: { rules: [...ruleIds] },
    });
    await this.load(bucket);
  }

  private async removeAll(bucket: string): Promise<void> {
    await this.buckets.deleteAllReplicationRules({ bucket_name: bucket });
    await this.load(bucket);
  }
}
