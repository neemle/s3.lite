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
} from '@angular/core';
import { MatProgressBar } from '@angular/material/progress-bar';
import { ErrorBanner } from '../../../shared/error-banner/error-banner';
import { MetricsStore } from '../data/metrics-store';
import { sortedServers, summarize } from '../data/info-summary';
import { ServerCard } from '../server-card/server-card';

/** Server information (React "Info" tab): counters, backend and the servers with their drives. */
@Component({
  selector: 'app-info-tab',
  imports: [ErrorBanner, MatProgressBar, ServerCard],
  templateUrl: './info-tab.html',
  styleUrl: './info-tab.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class InfoTab {
  protected readonly store = inject(MetricsStore);

  protected readonly counters = computed(() => {
    const info = this.store.info();
    return info ? summarize(info) : [];
  });
  protected readonly servers = computed(() => {
    const info = this.store.info();
    return info ? sortedServers(info) : [];
  });
  protected readonly backend = computed(() => this.store.info()?.backend);
}
