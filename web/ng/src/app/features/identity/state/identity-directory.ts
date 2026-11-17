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
