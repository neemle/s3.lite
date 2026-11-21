import { Injectable, effect, signal } from '@angular/core';

export type ThemeMode = 'auto' | 'light' | 'dark';

const KEY = 's3lite-console-theme';

function stored(): ThemeMode {
  try {
    const value = localStorage.getItem(KEY);
    return value === 'light' || value === 'dark' ? value : 'auto';
  } catch {
    return 'auto';
  }
}

/**
 * The theme the user picked: light, dark or automatic (the system setting). The tokens of the design system answer to the
 * `data-theme` attribute of the root element; with none, to the system.
 */
@Injectable({ providedIn: 'root' })
export class ThemeService {
  readonly mode = signal<ThemeMode>(stored());

  constructor() {
    effect(() => {
      if (typeof document === 'undefined') {
        return;
      }
      const mode = this.mode();
      if (mode === 'auto') {
        document.documentElement.removeAttribute('data-theme');
      } else {
        document.documentElement.setAttribute('data-theme', mode);
      }
    });
  }

  set(mode: ThemeMode): void {
    this.mode.set(mode);
    try {
      if (mode === 'auto') {
        localStorage.removeItem(KEY);
      } else {
        localStorage.setItem(KEY, mode);
      }
    } catch {
      // The choice then lasts until the page is reloaded.
    }
  }
}
