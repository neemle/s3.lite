import {
  ChangeDetectionStrategy,
  Component,
  computed,
  input,
} from '@angular/core';
import {
  ADVANCED_RESOURCES,
  DashboardTab,
  LayoutRow,
  PanelDef,
  TAB_LAYOUT,
  panelById,
} from '../data/widget-catalog';
import { WidgetPanel } from '../widget-panel/widget-panel';

interface Row {
  readonly panels: readonly PanelDef[];
}

interface Section {
  readonly heading: string;
  readonly rows: readonly Row[];
}

function toRows(layout: readonly LayoutRow[]): Row[] {
  return layout.map((ids) => ({
    panels: ids.flatMap((id) => panelById(id) ?? []),
  }));
}

/** A grid of widget cards: Usage, Traffic or Resources (plus its Advanced rows). */
@Component({
  selector: 'app-widget-tab',
  imports: [WidgetPanel],
  templateUrl: './widget-tab.html',
  styleUrl: './widget-tab.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class WidgetTab {
  readonly tab = input.required<DashboardTab>();
  readonly span = input.required<number>();
  readonly reload = input(0);

  protected readonly sections = computed<readonly Section[]>(() => {
    const main: Section = { heading: '', rows: toRows(TAB_LAYOUT[this.tab()]) };
    if (this.tab() !== 'resources') {
      return [main];
    }
    return [main, { heading: 'Advanced', rows: toRows(ADVANCED_RESOURCES) }];
  });
}
