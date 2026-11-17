import { Injectable, inject } from '@angular/core';
import { ServiceAccount } from '../../../api/models/service-account';
import { ServiceAccountCreds } from '../../../api/models/service-account-creds';
import { ServiceAccountRequestCreds } from '../../../api/models/service-account-request-creds';
import { ServiceAccounts } from '../../../api/models/service-accounts';
import { UpdateServiceAccountRequest } from '../../../api/models/update-service-account-request';
import { PolicyService } from '../../../api/services/policy.service';
import { ServiceAccountService } from '../../../api/services/service-account.service';
import { listState } from '../../../shared/list-state';

export type AccessKeyRow = ServiceAccounts[number];

function byKey(a: AccessKeyRow, b: AccessKeyRow): number {
  return (a.accessKey ?? '').localeCompare(b.accessKey ?? '');
}

/** Server state of the signed-in user's access keys (service accounts) and their mutations. */
@Injectable({ providedIn: 'root' })
export class AccessKeysStore {
  private readonly accounts = inject(ServiceAccountService);
  private readonly policies = inject(PolicyService);
  private readonly list = listState<AccessKeyRow>();

  readonly keys = this.list.items;
  readonly loading = this.list.loading;
  readonly error = this.list.error;

  load(): Promise<void> {
    return this.list.load(async () => {
      const keys = await this.accounts.listUserServiceAccounts();
      return [...(keys ?? [])].sort(byKey);
    });
  }

  /** Creates the key; the returned secret is not retrievable afterwards. */
  async create(body: ServiceAccountRequestCreds): Promise<ServiceAccountCreds> {
    const creds = await this.accounts.createServiceAccountCreds({ body });
    await this.load();
    return creds;
  }

  get(accessKey: string): Promise<ServiceAccount> {
    return this.accounts.getServiceAccount({ access_key: accessKey });
  }

  update(accessKey: string, body: UpdateServiceAccountRequest): Promise<void> {
    return this.accounts.updateServiceAccount({ access_key: accessKey, body });
  }

  async remove(accessKey: string): Promise<void> {
    await this.accounts.deleteServiceAccount({ access_key: accessKey });
    await this.load();
  }

  async removeMany(accessKeys: readonly string[]): Promise<void> {
    await this.accounts.deleteMultipleServiceAccounts({
      body: [...accessKeys],
    });
    await this.load();
  }

  /** Effective policy JSON of the signed-in user (starting point of a restriction). */
  userPolicy(): Promise<string> {
    return this.policies.getUserPolicy();
  }
}
