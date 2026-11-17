import {
  ChangeDetectionStrategy,
  Component,
  computed,
  input,
} from '@angular/core';
import { formatNumber } from '../../data/format';
import { BarDatum, ValueFormatter } from '../chart-types';

/** Horizontal bars with the label above each bar, scaled to the largest value. */
@Component({
  selector: 'app-bar-chart',
  templateUrl: './bar-chart.html',
  styleUrl: './bar-chart.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class BarChart {
  readonly bars = input.required<readonly BarDatum[]>();
  readonly format = input<ValueFormatter>(formatNumber);

  protected readonly rows = computed(() => {
    const max = Math.max(...this.bars().map((b) => b.value), 1);
    return this.bars().map((bar) => ({
      label: bar.label,
      text: this.format()(bar.value),
      percent: (bar.value / max) * 100,
    }));
  });
}
