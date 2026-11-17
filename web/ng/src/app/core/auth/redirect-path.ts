import { Injectable, inject } from '@angular/core';
import { BrowserStorage, STORAGE_KEYS } from '../storage/browser-storage';

export const DEFAULT_LANDING = '/browser';
const NEVER_REMEMBER = /^\/(login|logout|oauth_callback)(\/|\?|$)/;

/** Remembers the deep link a visitor wanted before being sent to the login page. */
@Injectable({ providedIn: 'root' })
export class RedirectPath {
  private readonly storage = inject(BrowserStorage);

  remember(url: string): void {
    if (url && url !== '/' && !NEVER_REMEMBER.test(url)) {
      this.storage.set('session', STORAGE_KEYS.redirectPath, url);
    }
  }

  /** Returns the remembered path (once) or the given fallback. */
  consume(fallback = DEFAULT_LANDING): string {
    const path = this.storage.get('session', STORAGE_KEYS.redirectPath);
    this.storage.remove('session', STORAGE_KEYS.redirectPath);
    return path || fallback;
  }
}
