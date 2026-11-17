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
