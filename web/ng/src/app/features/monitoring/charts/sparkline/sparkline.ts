import {
  ChangeDetectionStrategy,
  Component,
  computed,
  input,
} from '@angular/core';

const WIDTH = 120;
const HEIGHT = 32;

/** Tiny trend line for stat cards. */
@Component({
  selector: 'app-sparkline',
  templateUrl: './sparkline.html',
  styleUrl: './sparkline.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class Sparkline {
  readonly values = input.required<readonly number[]>();

  protected readonly viewBox = `0 0 ${WIDTH} ${HEIGHT}`;

  protected readonly path = computed(() => {
    const values = this.values();
    if (values.length < 2) {
      return '';
    }
    const max = Math.max(...values, 1);
    return values
      .map((v, i) => {
        const x = (i / (values.length - 1)) * WIDTH;
        const y = HEIGHT - 2 - (v / max) * (HEIGHT - 4);
        return `${i === 0 ? 'M' : 'L'}${x.toFixed(1)},${y.toFixed(1)}`;
      })
      .join(' ');
  });
}
