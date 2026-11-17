import { Injectable, inject } from '@angular/core';
import { AccountService } from '../../../api/services/account.service';
import {
  BrowserStorage,
  STORAGE_KEYS,
} from '../../../core/storage/browser-storage';

/** The signed-in user's own account: identity and password change. */
@Injectable({ providedIn: 'root' })
export class AccountStore {
  private readonly api = inject(AccountService);
  private readonly storage = inject(BrowserStorage);

  /** Access key the user signed in with (kept in local storage by the login flow). */
  userName(): string {
    return this.storage.get('local', STORAGE_KEYS.userLoggedIn) ?? '';
  }

  /** Changes the own secret key; rejects with the ApiFailure (for example a wrong current key). */
  changePassword(current: string, replacement: string): Promise<void> {
    return this.api.accountChangePassword({
      body: { current_secret_key: current, new_secret_key: replacement },
    });
  }
}
