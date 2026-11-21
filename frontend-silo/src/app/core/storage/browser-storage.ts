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
import { Injectable } from '@angular/core';

export const STORAGE_KEYS = {
  redirectPath: 'redirect-path',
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
