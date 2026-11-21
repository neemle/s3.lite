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
import { Injectable, computed, inject } from '@angular/core';
import { KmsApIsResponse } from '../../../api/models/kms-ap-is-response';
import { KmsMetricsResponse } from '../../../api/models/kms-metrics-response';
import { KmsStatusResponse } from '../../../api/models/kms-status-response';
import { KmsVersionResponse } from '../../../api/models/kms-version-response';
import { KmsService } from '../../../api/services/kms.service';
import { section } from './kms-section';

/** The built-in single-key backend has no metrics, API list or version to show. */
const SECRET_KEY_BACKEND = 'SecretKey';

/** Server state of the KMS status page: status, version, metrics and supported APIs. */
@Injectable()
export class KmsStatusStore {
  private readonly kms = inject(KmsService);

  readonly status = section<KmsStatusResponse>();
  readonly version = section<KmsVersionResponse>();
  readonly metrics = section<KmsMetricsResponse>();
  readonly apis = section<KmsApIsResponse>();

  /** Whether the KMS is the plain secret-key backend (detail endpoints unavailable). */
  readonly secretKey = computed(
    () => this.status.value()?.name === SECRET_KEY_BACKEND,
  );

  loadStatus(): Promise<void> {
    return this.status.load(() => this.kms.kmsStatus());
  }

  /** Loads the sections the user may see; the detail sections need a real KMS. */
  loadDetails(allowed: {
    version: boolean;
    metrics: boolean;
    apis: boolean;
  }): Promise<unknown> {
    return Promise.all([
      allowed.version && this.version.load(() => this.kms.kmsVersion()),
      allowed.metrics && this.metrics.load(() => this.kms.kmsMetrics()),
      allowed.apis && this.apis.load(() => this.kms.kmsapIs()),
    ]);
  }
}
