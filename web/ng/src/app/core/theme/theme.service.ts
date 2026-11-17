import { DOCUMENT } from '@angular/common';
import { Injectable, effect, inject, signal } from '@angular/core';
import { SessionStore } from '../auth/session-store';
import { BrowserStorage, STORAGE_KEYS } from '../storage/browser-storage';
import { customStyleTokens, decodeCustomStyles } from './custom-styles';

/** Light/dark mode (persisted under the React key) and server supplied token overrides. */
@Injectable({ providedIn: 'root' })
export class ThemeService {
  private readonly root = inject(DOCUMENT).documentElement;
  private readonly storage = inject(BrowserStorage);
  private readonly session = inject(SessionStore);
  private readonly darkState = signal(this.initialDark());
  private appliedTokens: string[] = [];

  readonly dark = this.darkState.asReadonly();

  constructor() {
    effect(() =>
      this.root.setAttribute('data-theme', this.darkState() ? 'dark' : 'light'),
    );
    effect(() => this.applyCustomStyles(this.session.session()?.customStyles));
  }

  toggle(): void {
    this.darkState.update((dark) => !dark);
    this.storage.set(
      'local',
      STORAGE_KEYS.darkMode,
      this.darkState() ? 'on' : 'off',
    );
  }

  private initialDark(): boolean {
    const stored = this.storage.get('local', STORAGE_KEYS.darkMode);
    return stored
      ? stored === 'on'
      : matchMedia('(prefers-color-scheme: dark)').matches;
  }

  private applyCustomStyles(encoded: string | undefined): void {
    this.appliedTokens.forEach((name) => this.root.style.removeProperty(name));
    const tokens = Object.entries(
      customStyleTokens(decodeCustomStyles(encoded) ?? {}),
    );
    const defined = tokens.filter(
      (entry): entry is [string, string] => !!entry[1],
    );
    defined.forEach(([name, value]) =>
      this.root.style.setProperty(name, value),
    );
    this.appliedTokens = defined.map(([name]) => name);
  }
}
