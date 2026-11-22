// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { Injectable, inject } from '@angular/core';
import { BucketReplicationRule } from '../../api/models/bucket-replication-rule';
import { MultiBucketReplicationEdit } from '../../api/models/multi-bucket-replication-edit';
import { AdminApi } from '../admin-api';
import { ReplicationRule } from '../s3-xml/replication-xml';
import { S3Api } from '../signing/s3-api';
import { ApiError } from '../signing/signed-http';
import { consoleRuleOf, editedRuleOf } from './reshape';

/** The replication rules of a bucket: read as the console shows them, changed by writing the whole document back. */
@Injectable({ providedIn: 'root' })
export class ReplicationRules {
  private readonly s3 = inject(S3Api);
  private readonly admin = inject(AdminApi);

  /** The rules in the shape of the console, each with what its remote target says (bandwidth, health check, sync mode). */
  async list(bucket: string): Promise<BucketReplicationRule[]> {
    const [{ rules }, targets] = await Promise.all([this.s3.replication(bucket), this.admin.replicationTargets(bucket)]);
    return rules.map((rule) => consoleRuleOf(rule, targets.find((target) => target.arn === rule.destination)));
  }

  async one(bucket: string, id: string): Promise<BucketReplicationRule> {
    const found = (await this.list(bucket)).find((rule) => rule.id === id);
    if (!found) {
      throw new ApiError(404, 'The bucket has no replication rule with this id');
    }
    return found;
  }

  /** Adds a rule. A remote target that the rule does not end up using (the write failed) is taken back. */
  async add(bucket: string, rule: ReplicationRule): Promise<void> {
    try {
      await this.rewrite(bucket, (rules) => [...rules, rule]);
    } catch (error) {
      await this.dropUnused(bucket, [rule.destination]).catch(() => undefined);
      throw error;
    }
  }

  async edit(bucket: string, id: string, edit: MultiBucketReplicationEdit): Promise<void> {
    await this.rewrite(bucket, (rules) => {
      this.require(rules, id);
      return rules.map((rule) => (rule.id === id ? editedRuleOf(rule, edit) : rule));
    });
  }

  /** Removes the rules with these ids; the remote targets that no rule uses any more go with them. */
  async remove(bucket: string, ids: readonly string[]): Promise<void> {
    await this.rewrite(bucket, (rules) => {
      ids.forEach((id) => this.require(rules, id));
      return rules.filter((rule) => !ids.includes(rule.id));
    });
  }

  async removeAll(bucket: string): Promise<void> {
    await this.rewrite(bucket, () => []);
  }

  private require(rules: readonly ReplicationRule[], id: string): void {
    if (!rules.some((rule) => rule.id === id)) {
      throw new ApiError(404, 'The bucket has no replication rule with this id');
    }
  }

  /** Writes the rules `change` makes from the current ones, then drops the targets nobody uses. No rules removes the document, and the server takes every target of the bucket with it. */
  private async rewrite(bucket: string, change: (rules: readonly ReplicationRule[]) => ReplicationRule[]): Promise<void> {
    const before = await this.s3.replication(bucket);
    const rules = change(before.rules);
    if (rules.length === 0) {
      await this.s3.deleteReplication(bucket);
      return;
    }
    await this.s3.setReplication(bucket, { role: before.role, rules });
    await this.dropUnused(bucket, before.rules.map((rule) => rule.destination));
  }

  /** Removes those of the remote targets that no rule names any more. */
  private async dropUnused(bucket: string, arns: readonly string[]): Promise<void> {
    const { rules } = await this.s3.replication(bucket);
    const used = new Set(rules.map((rule) => rule.destination));
    for (const arn of new Set(arns)) {
      if (!used.has(arn)) {
        await this.admin.removeReplicationTarget(bucket, arn);
      }
    }
  }
}
