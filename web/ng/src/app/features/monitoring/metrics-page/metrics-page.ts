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
