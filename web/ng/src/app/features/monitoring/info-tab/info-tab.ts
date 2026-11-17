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
