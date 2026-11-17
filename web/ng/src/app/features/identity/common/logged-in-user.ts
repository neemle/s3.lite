import { Injectable, inject } from '@angular/core';
import {
  BrowserStorage,
  STORAGE_KEYS,
} from '../../../core/storage/browser-storage';

/** Access key the current session was opened with (stored by the login flow). */
@Injectable({ providedIn: 'root' })
export class LoggedInUser {
  private readonly storage = inject(BrowserStorage);

  name(): string {
    return this.storage.get('local', STORAGE_KEYS.userLoggedIn) ?? '';
  }

  is(user: string): boolean {
    return user !== '' && this.name() === user;
  }
}
