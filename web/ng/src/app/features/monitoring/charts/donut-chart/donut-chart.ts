import {
  ChangeDetectionStrategy,
  Component,
  computed,
  input,
} from '@angular/core';
import { formatNumber } from '../../data/format';
import { Slice, ValueFormatter } from '../chart-types';

const RADIUS = 40;
const CIRCUMFERENCE = 2 * Math.PI * RADIUS;

interface Arc {
  readonly color: string;
  readonly dash: string;
  readonly offset: number;
}

/** Donut of slices with a centre label and a legend. */
@Component({
  selector: 'app-donut-chart',
  templateUrl: './donut-chart.html',
  styleUrl: './donut-chart.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class DonutChart {
  readonly slices = input.required<readonly Slice[]>();
  readonly centre = input('');
  readonly format = input<ValueFormatter>(formatNumber);

  protected readonly radius = RADIUS;

  protected readonly arcs = computed<readonly Arc[]>(() => {
    const total = this.slices().reduce((sum, s) => sum + s.value, 0) || 1;
    let consumed = 0;
    return this.slices().map((slice) => {
      const length = (slice.value / total) * CIRCUMFERENCE;
      const arc = {
        color: slice.color,
        dash: `${length} ${CIRCUMFERENCE - length}`,
        offset: -consumed,
      };
      consumed += length;
      return arc;
    });
  });
}
