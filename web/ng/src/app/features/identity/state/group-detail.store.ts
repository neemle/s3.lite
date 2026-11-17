import { Injectable, computed, inject, signal } from '@angular/core';
import { Group } from '../../../api/models/group';
import { GroupService } from '../../../api/services/group.service';
import { PolicyService } from '../../../api/services/policy.service';
import { toApiFailure } from '../../../core/http/api-failure';
import { sortNames, splitPolicies } from '../common/names';

const ENABLED = 'enabled';

/** Server state of one group; provided by the details page, one instance per visit. */
@Injectable()
export class GroupDetailStore {
  private readonly api = inject(GroupService);
  private readonly policyApi = inject(PolicyService);
  private readonly groupState = signal<Group | null>(null);
  private readonly loadingState = signal(false);
  private readonly errorState = signal<string | null>(null);
  private generation = 0;

  readonly loading = this.loadingState.asReadonly();
  readonly error = this.errorState.asReadonly();
  readonly enabled = computed(() => this.groupState()?.status === ENABLED);
  readonly members = computed(() =>
    sortNames(this.groupState()?.members ?? []),
  );
  readonly policies = computed(() =>
    sortNames(splitPolicies(this.groupState()?.policy)),
  );

  async load(name: string): Promise<void> {
    const mine = ++this.generation;
    this.loadingState.set(true);
    this.errorState.set(null);
    try {
      const group = await this.api.groupInfo({ name });
      if (mine === this.generation) {
        this.groupState.set(group);
      }
    } catch (error) {
      if (mine === this.generation) {
        this.groupState.set(null);
        this.errorState.set(toApiFailure(error).message);
      }
    } finally {
      if (mine === this.generation) {
        this.loadingState.set(false);
      }
    }
  }

  async setEnabled(name: string, enabled: boolean): Promise<void> {
    await this.update(name, this.members(), enabled);
  }

  async setMembers(name: string, members: readonly string[]): Promise<void> {
    await this.update(name, members, this.enabled());
  }

  /** Replaces the policies of the group; an empty list clears them. */
  async setPolicies(name: string, policies: readonly string[]): Promise<void> {
    await this.policyApi.setPolicyMultiple({
      body: { name: [...policies], groups: [name] },
    });
    await this.load(name);
  }

  async remove(name: string): Promise<void> {
    await this.api.removeGroup({ name });
  }

  private async update(
    name: string,
    members: readonly string[],
    enabled: boolean,
  ): Promise<void> {
    const status = enabled ? ENABLED : 'disabled';
    await this.api.updateGroup({
      name,
      body: { members: [...members], status },
    });
    await this.load(name);
  }
}
