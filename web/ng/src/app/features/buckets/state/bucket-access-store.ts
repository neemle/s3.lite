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
