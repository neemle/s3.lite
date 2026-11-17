import { Injectable, inject } from '@angular/core';
import { ServiceAccounts } from '../../../api/models/service-accounts';
import { ServiceAccountService } from '../../../api/services/service-account.service';
import { UserService } from '../../../api/services/user.service';
import { listState } from '../../../shared/list-state';

export type AccessKeyRow = ServiceAccounts[number];

/** Access keys (service accounts) of one user; provided by the panel, one instance per visit. */
@Injectable()
export class UserAccountsStore {
  private readonly users = inject(UserService);
  private readonly accounts = inject(ServiceAccountService);
  private readonly state = listState<AccessKeyRow>();

  readonly items = this.state.items;
  readonly loading = this.state.loading;
  readonly error = this.state.error;

  load(user: string): Promise<void> {
    return this.state.load(async () => {
      const rows = await this.users.listAUserServiceAccounts({ name: user });
      return [...rows].sort((a, b) =>
        (a.accessKey ?? '').localeCompare(b.accessKey ?? ''),
      );
    });
  }

  /** One key goes through DELETE /service-accounts/{key}, several through the bulk call. */
  async remove(accessKeys: readonly string[]): Promise<void> {
    if (accessKeys.length === 1) {
      await this.accounts.deleteServiceAccount({ access_key: accessKeys[0] });
      return;
    }
    await this.accounts.deleteMultipleServiceAccounts({
      body: [...accessKeys],
    });
  }
}
