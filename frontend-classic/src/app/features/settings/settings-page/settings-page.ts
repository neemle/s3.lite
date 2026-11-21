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
import {
  ChangeDetectionStrategy,
  Component,
  computed,
  inject,
  signal,
} from '@angular/core';
import { MatIcon } from '@angular/material/icon';
import { MatTabLink, MatTabNav, MatTabNavPanel } from '@angular/material/tabs';
import { RouterLink, RouterLinkActive, RouterOutlet } from '@angular/router';
import { ErrorBanner } from '../../../shared/error-banner/error-banner';
import { PageHeader } from '../../../shared/page-header/page-header';
import { ConfigTransfer } from '../config-transfer/config-transfer';
import { SettingsApi } from '../data/settings-api';
import { injectCanConfigure } from '../data/settings-access';
import { SettingsEvents } from '../data/settings-events';
import { availableSubsystems } from '../data/subsystems';

/** `settings/configurations`: header with export/import, one tab per subsystem, help box. */
@Component({
  selector: 'app-settings-page',
  imports: [
    ConfigTransfer,
    ErrorBanner,
    MatIcon,
    MatTabLink,
    MatTabNav,
    MatTabNavPanel,
    PageHeader,
    RouterLink,
    RouterLinkActive,
    RouterOutlet,
  ],
  providers: [SettingsEvents],
  templateUrl: './settings-page.html',
  styleUrl: './settings-page.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class SettingsPage {
  private readonly api = inject(SettingsApi);
  protected readonly events = inject(SettingsEvents);
  protected readonly canConfigure = injectCanConfigure();
  private readonly serverList = signal<readonly string[]>([]);
  protected readonly tabs = computed(() =>
    availableSubsystems(this.serverList()),
  );

  constructor() {
    void this.loadSubsystems();
  }

  /** A failed list keeps every tab, like the React console does. */
  private async loadSubsystems(): Promise<void> {
    try {
      this.serverList.set(await this.api.listSubsystems());
    } catch {
      this.serverList.set([]);
    }
  }
}
