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
