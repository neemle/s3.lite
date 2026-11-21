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
