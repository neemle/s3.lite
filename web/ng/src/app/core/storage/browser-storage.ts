import { Injectable } from '@angular/core';

export const STORAGE_KEYS = {
  redirectPath: 'redirect-path',
  authState: 'auth-state',
  userLoggedIn: 'userLoggedIn',
  sidebarOpen: 'sidebarOpen',
  darkMode: 'dark-mode',
} as const;

type Area = 'local' | 'session';

/** Storage access that never throws (private windows, blocked site data). */
@Injectable({ providedIn: 'root' })
export class BrowserStorage {
  get(area: Area, key: string): string | null {
    try {
      return this.area(area).getItem(key);
    } catch {
      return null;
    }
  }

  set(area: Area, key: string, value: string): void {
    try {
      this.area(area).setItem(key, value);
    } catch {
      /* storage unavailable: state is simply not persisted */
    }
  }

  remove(area: Area, key: string): void {
    try {
      this.area(area).removeItem(key);
    } catch {
      /* storage unavailable */
    }
  }

  private area(area: Area): Storage {
    return area === 'local' ? localStorage : sessionStorage;
  }
}
