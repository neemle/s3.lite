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
import { Injectable, inject, signal } from '@angular/core';
import { BrowserStorage, STORAGE_KEYS } from '../storage/browser-storage';

/** UI state of the shell: sidebar visibility, persisted per browser. */
@Injectable({ providedIn: 'root' })
export class LayoutState {
  private readonly storage = inject(BrowserStorage);
  private readonly openState = signal(
    this.storage.get('local', STORAGE_KEYS.sidebarOpen) !== 'false',
  );

  readonly sidebarOpen = this.openState.asReadonly();

  toggleSidebar(): void {
    this.openState.update((open) => !open);
    this.storage.set(
      'local',
      STORAGE_KEYS.sidebarOpen,
      String(this.openState()),
    );
  }
}
