// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { Injectable, inject } from '@angular/core';
import { MultiBucketReplication } from '../../api/models/multi-bucket-replication';
import { MultiBucketResponseItem } from '../../api/models/multi-bucket-response-item';
import { MultiBucketResponseState } from '../../api/models/multi-bucket-response-state';
import { AdminApi } from '../admin-api';
import { ReplicationRules } from './replication-rules';
import { newRuleOf, targetOf } from './reshape';
import { RuleIds } from './rule-ids';

/** Sets up replication for several pairs of buckets: a remote target for each, then the rule that uses it. */
@Injectable({ providedIn: 'root' })
export class ReplicationSetup {
  private readonly admin = inject(AdminApi);
  private readonly rules = inject(ReplicationRules);
  private readonly ids = inject(RuleIds);

  /** One result per pair; a pair that fails does not stop the others. */
  async apply(request: MultiBucketReplication): Promise<MultiBucketResponseState> {
    const replicationState: MultiBucketResponseItem[] = [];
    for (const { originBucket = '', destinationBucket = '' } of request.bucketsRelation) {
      const item: MultiBucketResponseItem = { originBucket, targetBucket: destinationBucket, errorString: '' };
      try {
        const arn = await this.admin.setReplicationTarget(originBucket, targetOf(request, originBucket, destinationBucket));
        await this.rules.add(originBucket, newRuleOf(request, this.ids.next(), arn));
      } catch (error) {
        item.errorString = error instanceof Error ? error.message : String(error);
      }
      replicationState.push(item);
    }
    return { replicationState };
  }
}
