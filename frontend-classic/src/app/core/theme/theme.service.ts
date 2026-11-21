// This file is part of MinIO Console Server
// Copyright (c) 2023 MinIO, Inc.
//
// This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later version.
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the implied warranty
// of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU Affero General Public License for more details.
// You should have received a copy of the GNU Affero General Public License along with this program. If not, see
// <http://www.gnu.org/licenses/>.
//
// Modified (AGPL-3.0 section 5(a)): ported from React to Angular and adapted to the s3.lite server by the s3.lite authors,
// last changed 2026-11-21.
// SPDX-License-Identifier: AGPL-3.0-or-later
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
