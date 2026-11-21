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
  OnInit,
  inject,
  signal,
} from '@angular/core';
import { MatButton } from '@angular/material/button';
import { MatIcon } from '@angular/material/icon';
import { MatTab, MatTabContent, MatTabGroup } from '@angular/material/tabs';
import { PermissionService } from '../../../core/permissions/permission.service';
import { SCOPES } from '../../../core/permissions/scopes';
import { ErrorBanner } from '../../../shared/error-banner/error-banner';
import { PageHeader } from '../../../shared/page-header/page-header';
import { InfoTab } from '../info-tab/info-tab';
import { MetricsStore } from '../data/metrics-store';
import { DashboardTab } from '../data/widget-catalog';
import {
  DEFAULT_SPAN_SECONDS,
  TimeRangeSelect,
} from '../time-range-select/time-range-select';
import { UnavailableState } from '../unavailable-state/unavailable-state';
import { WidgetTab } from '../widget-tab/widget-tab';

interface ChartTab {
  readonly id: DashboardTab;
  readonly label: string;
}

/** Metrics dashboard: server info from /admin/info plus Prometheus-backed widget tabs. */
@Component({
  selector: 'app-metrics-page',
  imports: [
    ErrorBanner,
    InfoTab,
    MatButton,
    MatIcon,
    MatTab,
    MatTabContent,
    MatTabGroup,
    PageHeader,
    TimeRangeSelect,
    UnavailableState,
    WidgetTab,
  ],
  templateUrl: './metrics-page.html',
  styleUrl: './metrics-page.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class MetricsPage implements OnInit {
  protected readonly store = inject(MetricsStore);
  private readonly permissions = inject(PermissionService);

  protected readonly allowed = () =>
    this.permissions.can(SCOPES.adminServerInfo);
  protected readonly chartTabs: readonly ChartTab[] = [
    { id: 'usage', label: 'Usage' },
    { id: 'traffic', label: 'Traffic' },
    { id: 'resources', label: 'Resources' },
  ];
  protected readonly span = signal(DEFAULT_SPAN_SECONDS);
  protected readonly reloadTick = signal(0);
  protected readonly tabIndex = signal(0);

  ngOnInit(): void {
    if (this.allowed()) {
      void this.store.load();
    }
  }

  protected refresh(): void {
    void this.store.load();
    this.reloadTick.update((n) => n + 1);
  }
}
