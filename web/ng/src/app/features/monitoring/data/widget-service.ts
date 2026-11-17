import { Injectable, inject } from '@angular/core';
import { SystemService } from '../../../api/services/system.service';
import { PanelDef } from './widget-catalog';
import {
  EMPTY_MODEL,
  GroupItem,
  WidgetModel,
  modelText,
  parseWidget,
} from './widget-parse';

/** Query window of a widget request, in epoch seconds. */
export interface TimeWindow {
  readonly start: number;
  readonly end: number;
  readonly step: number;
}

const POINTS_PER_CHART = 120;
const MIN_STEP_SECONDS = 15;

/** The last `spanSeconds` ending now, sampled at about 120 points. */
export function windowFor(spanSeconds: number, nowMs = Date.now()): TimeWindow {
  const end = Math.floor(nowMs / 1000);
  const step = Math.max(
    Math.floor(spanSeconds / POINTS_PER_CHART),
    MIN_STEP_SECONDS,
  );
  return { start: end - spanSeconds, end, step };
}

/** Loads a dashboard widget (GET /admin/info/widgets/{id}) and reduces it for drawing. */
@Injectable({ providedIn: 'root' })
export class WidgetService {
  private readonly api = inject(SystemService);

  async load(def: PanelDef, window: TimeWindow): Promise<WidgetModel> {
    if (def.parts) {
      return this.loadGroup(def.parts, window);
    }
    const details = await this.api.dashboardWidgetDetails({
      widgetId: def.id,
      start: window.start,
      end: window.end,
      step: window.step,
    });
    return parseWidget(details, def);
  }

  private async loadGroup(
    parts: readonly PanelDef[],
    window: TimeWindow,
  ): Promise<WidgetModel> {
    const models = await Promise.all(parts.map((p) => this.load(p, window)));
    const items: GroupItem[] = parts.map((p, i) => ({
      label: p.title,
      text: modelText(models[i] ?? EMPTY_MODEL),
    }));
    return { kind: 'group', items };
  }
}
