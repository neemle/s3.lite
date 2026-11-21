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
  input,
} from '@angular/core';
import { KmsMetricsResponse } from '../../../../api/models/kms-metrics-response';
import { latencyBars, requestTiles, systemTiles } from '../kms-format';

/** KMS request counters, process figures and the latency histogram as CSS bars. */
@Component({
  selector: 'app-kms-metrics-panel',
  templateUrl: './kms-metrics-panel.html',
  styleUrl: './kms-metrics-panel.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class KmsMetricsPanel {
  readonly metrics = input.required<KmsMetricsResponse>();

  protected readonly requests = computed(() => requestTiles(this.metrics()));
  protected readonly system = computed(() => systemTiles(this.metrics()));
  protected readonly latency = computed(() => latencyBars(this.metrics()));
}
