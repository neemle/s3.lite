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
import { Injectable, inject } from '@angular/core';
import { BrowserStorage, STORAGE_KEYS } from '../storage/browser-storage';

export const DEFAULT_LANDING = '/browser';
const NEVER_REMEMBER = /^\/(login|logout)(\/|\?|$)/;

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
