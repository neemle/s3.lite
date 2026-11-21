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
import { LoginRequest } from '../../api/models/login-request';
import { AuthService } from '../../api/services/auth.service';
import { BrowserStorage, STORAGE_KEYS } from '../storage/browser-storage';
import { SessionStore } from './session-store';

/** Login and logout. The session itself is held by SessionStore; the credentials by the console adapter. */
@Injectable({ providedIn: 'root' })
export class Authenticator {
  private readonly auth = inject(AuthService);
  private readonly session = inject(SessionStore);
  private readonly storage = inject(BrowserStorage);

  async login(request: LoginRequest): Promise<void> {
    await this.auth.login({ body: request });
    this.storage.set(
      'local',
      STORAGE_KEYS.userLoggedIn,
      request.accessKey ?? '',
    );
    this.session.invalidate();
  }

  /** Always ends with a clean client, even when the call fails. */
  async logout(): Promise<void> {
    try {
      await this.auth.logout({ body: {} });
    } catch (error) {
      console.error(error);
    } finally {
      this.clearClient();
    }
  }

  private clearClient(): void {
    this.session.expire();
    this.storage.remove('local', STORAGE_KEYS.userLoggedIn);
    this.storage.remove('session', STORAGE_KEYS.redirectPath);
  }
}
