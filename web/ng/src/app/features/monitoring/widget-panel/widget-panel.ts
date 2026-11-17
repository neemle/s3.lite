import {
  ChangeDetectionStrategy,
  Component,
  computed,
  effect,
  inject,
  input,
  signal,
} from '@angular/core';
import { MatProgressBar } from '@angular/material/progress-bar';
import { BarChart } from '../charts/bar-chart/bar-chart';
import { DonutChart } from '../charts/donut-chart/donut-chart';
import { LineChart } from '../charts/line-chart/line-chart';
import { Sparkline } from '../charts/sparkline/sparkline';
import { toApiFailure } from '../../../core/http/api-failure';
import { formatterFor } from '../data/format';
import { PanelDef } from '../data/widget-catalog';
import { EMPTY_MODEL, WidgetModel } from '../data/widget-parse';
import { WidgetService, windowFor } from '../data/widget-service';

/** One dashboard card: loads its widget for the selected range and draws it. */
@Component({
  selector: 'app-widget-panel',
  imports: [BarChart, DonutChart, LineChart, MatProgressBar, Sparkline],
  templateUrl: './widget-panel.html',
  styleUrl: './widget-panel.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class WidgetPanel {
  readonly def = input.required<PanelDef>();
  /** Range length in seconds. */
  readonly span = input.required<number>();
  /** Bumped by the page to force a reload. */
  readonly reload = input(0);

  private readonly service = inject(WidgetService);
  private requestId = 0;

  protected readonly model = signal<WidgetModel>(EMPTY_MODEL);
  protected readonly loading = signal(false);
  protected readonly error = signal<string | null>(null);
  protected readonly format = computed(() => formatterFor(this.def().unit));

  constructor() {
    effect(() => {
      this.reload();
      void this.refresh(this.def(), this.span());
    });
  }

  private async refresh(def: PanelDef, span: number): Promise<void> {
    const id = ++this.requestId;
    this.loading.set(true);
    this.error.set(null);
    try {
      const model = await this.service.load(def, windowFor(span));
      if (id === this.requestId) {
        this.model.set(model);
      }
    } catch (error) {
      if (id === this.requestId) {
        this.error.set(toApiFailure(error).message);
      }
    } finally {
      if (id === this.requestId) {
        this.loading.set(false);
      }
    }
  }
}
