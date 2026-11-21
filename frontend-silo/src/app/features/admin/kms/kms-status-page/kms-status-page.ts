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
import { ChangeDetectionStrategy, Component, inject } from '@angular/core';
import { MatIcon } from '@angular/material/icon';
import { ErrorBanner } from '../../../../shared/error-banner/error-banner';
import { LoadingState } from '../../../../shared/loading-state/loading-state';
import { PageHeader } from '../../../../shared/page-header/page-header';
import { ADMIN_SCOPES } from '../../common/admin-scopes';
import { kmsCan } from '../../common/kms-access';
import { KmsMetricsPanel } from '../kms-metrics-panel/kms-metrics-panel';
import { KmsStatusStore } from '../kms-status.store';

/** Encryption (KMS) status: endpoints, version, request metrics and supported APIs. */
@Component({
  selector: 'app-kms-status-page',
  imports: [ErrorBanner, KmsMetricsPanel, LoadingState, MatIcon, PageHeader],
  providers: [KmsStatusStore],
  templateUrl: './kms-status-page.html',
  styleUrl: './kms-status-page.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class KmsStatusPage {
  protected readonly store = inject(KmsStatusStore);
  protected readonly canStatus = kmsCan(ADMIN_SCOPES.kmsStatus);
  protected readonly canMetrics = kmsCan(ADMIN_SCOPES.kmsMetrics);
  protected readonly canApis = kmsCan(ADMIN_SCOPES.kmsApis);
  protected readonly canVersion = kmsCan(ADMIN_SCOPES.kmsVersion);

  constructor() {
    void this.init();
  }

  private async init(): Promise<void> {
    if (!this.canStatus()) {
      return;
    }
    await this.store.loadStatus();
    if (this.store.status.value() && !this.store.secretKey()) {
      await this.store.loadDetails({
        version: this.canVersion(),
        metrics: this.canMetrics(),
        apis: this.canApis(),
      });
    }
  }
}
