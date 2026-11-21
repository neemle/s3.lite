// This file is part of MinIO Console Server
// Copyright (c) 2023 MinIO, Inc.
//
// This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later version.
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the implied warranty
// of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU Affero General Public License for more details.
// You should have received a copy of the GNU Affero General Public License along with this program. If not, see
// <http://www.gnu.org/licenses/>.
//
// Modified (AGPL-3.0 section 5(a)): ported from React to Angular and adapted to the s3.lite server by the s3.lite authors,
// last changed 2026-11-21.
// SPDX-License-Identifier: AGPL-3.0-or-later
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
