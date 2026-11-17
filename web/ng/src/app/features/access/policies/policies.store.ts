import { Injectable, inject } from '@angular/core';
import { Policy } from '../../../api/models/policy';
import { PolicyService } from '../../../api/services/policy.service';
import { listState } from '../../../shared/list-state';

/** Server state of the policy list (GET /policies and its mutations). */
@Injectable({ providedIn: 'root' })
export class PoliciesStore {
  private readonly api = inject(PolicyService);
  private readonly list = listState<Policy>();

  readonly policies = this.list.items;
  readonly loading = this.list.loading;
  readonly error = this.list.error;

  load(): Promise<void> {
    return this.list.load(async () => {
      const res = await this.api.listPolicies();
      return [...(res.policies ?? [])].sort((a, b) =>
        (a.name ?? '').localeCompare(b.name ?? ''),
      );
    });
  }

  /** Creates or replaces (the API updates by re-posting) a policy; rejects with the ApiFailure. */
  async save(name: string, policy: string): Promise<void> {
    await this.api.addPolicy({ body: { name, policy } });
  }

  /** Creates a policy and refreshes the list. */
  async add(name: string, policy: string): Promise<void> {
    await this.save(name, policy);
    await this.load();
  }

  async remove(name: string): Promise<void> {
    await this.api.removePolicy({ name });
    await this.load();
  }
}
