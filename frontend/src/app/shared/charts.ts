import { ChangeDetectionStrategy, Component, computed, input } from '@angular/core';

/** The colours of the series; they come from the tokens, so they follow the theme. */
export const SERIES_COLORS = ['var(--c1)', 'var(--c2)', 'var(--c3)', 'var(--c4)', 'var(--c5)', 'var(--c6)'];

export interface Slice {
  label: string;
  value: number;
  /** The value as the reader should see it ("12 GiB"). */
  text: string;
  /** A colour; the next of the series when left out. */
  color?: string;
}

/**
 * A ring of slices that make a whole, with a figure in the middle and the legend beside it. The same numbers are in the
 * legend as text, so the chart is not the only way to read them.
 */
@Component({
  selector: 'app-donut',
  changeDetection: ChangeDetectionStrategy.OnPush,
  styles: `
    :host { display: flex; align-items: center; gap: var(--s5); flex-wrap: wrap; }
    .ring { position: relative; width: 9.5rem; height: 9.5rem; flex: none; }
    svg { width: 100%; height: 100%; transform: rotate(-90deg); }
    circle { fill: none; stroke-width: 14; }
    .track { stroke: var(--track); }
    .center { position: absolute; inset: 0; display: grid; place-content: center; text-align: center; line-height: 1.2; }
    .center strong { font-size: var(--fs-xl); font-weight: 650; font-variant-numeric: tabular-nums; }
    .center span { color: var(--text-2); font-size: var(--fs-sm); }
    ul { list-style: none; margin: 0; padding: 0; display: grid; gap: var(--s2); flex: 1; min-width: 9rem; }
    li { display: grid; grid-template-columns: auto 1fr auto; align-items: center; gap: var(--s2); }
    .swatch { width: 0.7rem; height: 0.7rem; border-radius: 3px; }
    li span.value { color: var(--text-2); font-variant-numeric: tabular-nums; }
  `,
  template: `
    <div class="ring" role="img" [attr.aria-label]="summary()">
      <svg viewBox="0 0 120 120" aria-hidden="true">
        <circle class="track" cx="60" cy="60" r="50" />
        @for (arc of arcs(); track arc.label) {
          <circle cx="60" cy="60" r="50" [attr.stroke]="arc.color" [attr.stroke-dasharray]="arc.dash" [attr.stroke-dashoffset]="arc.offset" stroke-linecap="butt" />
        }
      </svg>
      <div class="center">
        <strong>{{ centerValue() }}</strong>
        <span>{{ centerLabel() }}</span>
      </div>
    </div>
    <ul>
      @for (slice of legend(); track slice.label) {
        <li>
          <span class="swatch" [style.background]="slice.color"></span>
          <span>{{ slice.label }}</span>
          <span class="value">{{ slice.text }}</span>
        </li>
      }
    </ul>
  `,
})
export class Donut {
  readonly slices = input.required<Slice[]>();
  readonly centerValue = input('');
  readonly centerLabel = input('');

  protected readonly legend = computed(() => this.slices().map((slice, index) => ({ ...slice, color: slice.color ?? SERIES_COLORS[index % SERIES_COLORS.length] })));
  protected readonly summary = computed(() => `${this.centerValue()} ${this.centerLabel()}: ${this.legend().map((slice) => `${slice.label} ${slice.text}`).join(', ')}`);
  protected readonly arcs = computed(() => {
    const circumference = 2 * Math.PI * 50;
    const total = this.legend().reduce((sum, slice) => sum + Math.max(0, slice.value), 0);
    let before = 0;
    return total === 0
      ? []
      : this.legend()
          .filter((slice) => slice.value > 0)
          .map((slice) => {
            const length = (slice.value / total) * circumference;
            const arc = { label: slice.label, color: slice.color, dash: `${Math.max(length - 1, 0.5)} ${circumference}`, offset: -before };
            before += length;
            return arc;
          });
  });
}

export interface Bar {
  label: string;
  value: number;
  text: string;
  /** A second line under the label ("12 objects"). */
  note?: string;
}

/** Horizontal bars, one for each item, the longest filling the width; the figure is written beside each bar. */
@Component({
  selector: 'app-bars',
  changeDetection: ChangeDetectionStrategy.OnPush,
  styles: `
    ul { list-style: none; margin: 0; padding: 0; display: grid; gap: var(--s3); }
    li { display: grid; gap: var(--s1); }
    .top { display: flex; justify-content: space-between; gap: var(--s3); align-items: baseline; }
    .name { font-weight: 500; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; min-width: 0; }
    .top span.value { color: var(--text-2); font-variant-numeric: tabular-nums; white-space: nowrap; }
    .note { color: var(--text-3); font-size: var(--fs-xs); }
    .track { height: 0.55rem; border-radius: var(--r-pill); background: var(--track); overflow: hidden; }
    .fill { height: 100%; border-radius: var(--r-pill); background: var(--c1); min-width: 2px; transition: width var(--t) var(--ease); }
  `,
  template: `
    <ul>
      @for (bar of rows(); track bar.label) {
        <li>
          <div class="top"><span class="name" [title]="bar.label">{{ bar.label }}</span><span class="value">{{ bar.text }}</span></div>
          <div class="track" role="presentation"><div class="fill" [style.width.%]="bar.share"></div></div>
          @if (bar.note) {
            <span class="note">{{ bar.note }}</span>
          }
        </li>
      }
    </ul>
  `,
})
export class Bars {
  readonly items = input.required<Bar[]>();

  protected readonly rows = computed(() => {
    const max = Math.max(1, ...this.items().map((bar) => bar.value));
    return this.items().map((bar) => ({ ...bar, share: bar.value > 0 ? Math.max(1.5, (bar.value / max) * 100) : 0 }));
  });
}

export interface Column {
  label: string;
  value: number;
}

/** Vertical columns side by side, for a distribution: how many objects fall into each range of sizes. */
@Component({
  selector: 'app-columns',
  changeDetection: ChangeDetectionStrategy.OnPush,
  styles: `
    .scroller { overflow-x: auto; }
    .inner { min-width: 26rem; }
    .plot { display: grid; grid-auto-flow: column; grid-auto-columns: minmax(0, 1fr); gap: var(--s2); align-items: end; height: 9rem; border-bottom: 1px solid var(--line-strong); }
    .col { display: flex; flex-direction: column; justify-content: flex-end; align-items: center; height: 100%; gap: 2px; min-width: 0; }
    .col .bar { flex: none; width: 100%; max-width: 3rem; border-radius: 4px 4px 0 0; background: var(--c1); min-height: 2px; transition: height var(--t) var(--ease); }
    .col.empty .bar { background: var(--track); }
    .col .n { font-size: var(--fs-xs); color: var(--text-2); font-variant-numeric: tabular-nums; }
    .labels { display: grid; grid-auto-flow: column; grid-auto-columns: minmax(0, 1fr); gap: var(--s2); margin-top: var(--s2); }
    .labels span { text-align: center; font-size: var(--fs-xs); color: var(--text-3); overflow-wrap: anywhere; line-height: 1.2; }
  `,
  template: `
    <div class="scroller"><div class="inner">
    <div class="plot" role="img" [attr.aria-label]="summary()">
      @for (column of rows(); track column.label) {
        <div class="col" [class.empty]="column.value === 0" [title]="column.label + ': ' + column.value">
          <span class="n">{{ column.value || '' }}</span>
          <div class="bar" [style.height.%]="column.share"></div>
        </div>
      }
    </div>
    <div class="labels" aria-hidden="true">
      @for (column of rows(); track column.label) {
        <span>{{ column.label }}</span>
      }
    </div>
    </div></div>
  `,
})
export class Columns {
  readonly items = input.required<Column[]>();

  protected readonly summary = computed(() => this.items().map((column) => `${column.label}: ${column.value}`).join(', '));
  protected readonly rows = computed(() => {
    const max = Math.max(1, ...this.items().map((column) => column.value));
    return this.items().map((column) => ({ ...column, share: column.value > 0 ? Math.max(4, (column.value / max) * 78) : 0 }));
  });
}

export interface Cell {
  label: string;
  /** `ok`, `warn` or `bad`; anything else is drawn as a neutral cell. */
  state: string;
  /** A fill from 0 to 100, drawn at the bottom of the cell. */
  fill: number;
  detail: string;
}

/** A row of squares, one for each drive: its colour is the state, the fill is how full it is. */
@Component({
  selector: 'app-cells',
  changeDetection: ChangeDetectionStrategy.OnPush,
  styles: `
    .cells { display: flex; flex-wrap: wrap; gap: var(--s2); }
    .cell { position: relative; width: 3.25rem; height: 3.25rem; border-radius: var(--r-sm); border: 1.5px solid var(--line-strong); background: var(--surface-2); overflow: hidden; display: grid; place-items: end center; }
    .cell .level { position: absolute; inset: auto 0 0 0; background: var(--ok-soft); transition: height var(--t) var(--ease); }
    .cell.warn .level { background: var(--warn-soft); }
    .cell.bad .level { background: var(--bad-soft); }
    .cell.ok { border-color: color-mix(in srgb, var(--ok) 55%, var(--line)); }
    .cell.warn { border-color: var(--warn); }
    .cell.bad { border-color: var(--bad); }
    .cell span { position: relative; padding-bottom: 3px; font-size: var(--fs-xs); font-weight: 600; font-variant-numeric: tabular-nums; }
  `,
  template: `
    <div class="cells" role="list">
      @for (cell of items(); track cell.label) {
        <div class="cell" role="listitem" [class]="'cell ' + cell.state" [title]="cell.detail" [attr.aria-label]="cell.detail">
          <div class="level" [style.height.%]="cell.fill"></div>
          <span>{{ cell.label }}</span>
        </div>
      }
    </div>
  `,
})
export class Cells {
  readonly items = input.required<Cell[]>();
}
