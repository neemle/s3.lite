import { Injectable, inject, signal } from '@angular/core';
import { Policy } from '../../../api/models/policy';
import { PolicyService } from '../../../api/services/policy.service';
import { ApiFailure, toApiFailure } from '../../../core/http/api-failure';
import { listState } from '../../../shared/list-state';

/** What the page may fetch, decided by the caller's permissions. */
export interface PolicyScope {
  readonly policy: boolean;
  readonly users: boolean;
  readonly groups: boolean;
}

/** Server state of one policy page: the document and the users and groups it is attached to. */
@Injectable()
export class PolicyDetailsStore {
  private readonly api = inject(PolicyService);
  private readonly userList = listState<string>();
  private readonly groupList = listState<string>();
  private readonly policyState = signal<Policy | null>(null);
  private readonly loadingState = signal(false);
  private readonly errorState = signal<ApiFailure | null>(null);

  readonly policy = this.policyState.asReadonly();
  readonly loading = this.loadingState.asReadonly();
  readonly error = this.errorState.asReadonly();
  readonly users = this.userList.items;
  readonly groups = this.groupList.items;
  readonly usersError = this.userList.error;
  readonly groupsError = this.groupList.error;

  async load(name: string, scope: PolicyScope): Promise<void> {
    this.loadingState.set(true);
    this.errorState.set(null);
    this.policyState.set(null);
    const members = [
      scope.users ? this.loadUsers(name) : this.userList.load(async () => []),
      scope.groups
        ? this.loadGroups(name)
        : this.groupList.load(async () => []),
    ];
    try {
      this.policyState.set(
        scope.policy ? await this.api.policyInfo({ name }) : null,
      );
    } catch (failure) {
      this.errorState.set(toApiFailure(failure));
    }
    await Promise.all(members);
    this.loadingState.set(false);
  }

  async save(name: string, policy: string): Promise<void> {
    await this.api.addPolicy({ body: { name, policy } });
    this.policyState.set({ name, policy });
  }

  async remove(name: string): Promise<void> {
    await this.api.removePolicy({ name });
  }

  private loadUsers(name: string): Promise<void> {
    return this.userList.load(
      async () => (await this.api.listUsersForPolicy({ policy: name })) ?? [],
    );
  }

  private loadGroups(name: string): Promise<void> {
    return this.groupList.load(
      async () => (await this.api.listGroupsForPolicy({ policy: name })) ?? [],
    );
  }
}
