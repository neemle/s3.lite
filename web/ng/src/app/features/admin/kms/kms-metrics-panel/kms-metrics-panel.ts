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
