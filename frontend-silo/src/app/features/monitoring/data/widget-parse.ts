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
import { ResultTarget } from '../../../api/models/result-target';
import { WidgetDetails } from '../../../api/models/widget-details';
import { WidgetResult } from '../../../api/models/widget-result';
import {
  BarDatum,
  LineSeries,
  Point,
  Slice,
  colorAt,
} from '../charts/chart-types';
import { formatUnit } from './format';
import { PanelDef } from './widget-catalog';

export interface GroupItem {
  readonly label: string;
  readonly text: string;
}

/** What a widget renders, already reduced from the Prometheus-style payload. */
export type WidgetModel =
  | { readonly kind: 'empty' }
  | { readonly kind: 'value'; readonly text: string }
  | {
      readonly kind: 'spark';
      readonly text: string;
      readonly trend: readonly number[];
    }
  | {
      readonly kind: 'series';
      readonly series: readonly LineSeries[];
      readonly area: boolean;
    }
  | { readonly kind: 'bars'; readonly bars: readonly BarDatum[] }
  | {
      readonly kind: 'pie';
      readonly slices: readonly Slice[];
      readonly centre: string;
    }
  | { readonly kind: 'group'; readonly items: readonly GroupItem[] };

export const EMPTY_MODEL: WidgetModel = { kind: 'empty' };
const NOT_AVAILABLE = 'N/A';

/** `[timestamp, value]` samples as numbers, oldest first; malformed samples are dropped. */
export function toPoints(
  values: readonly unknown[] | null | undefined,
): Point[] {
  const points: Point[] = [];
  for (const sample of values ?? []) {
    if (Array.isArray(sample) && sample.length >= 2) {
      const x = Number(sample[0]);
      const y = Number(sample[1]);
      if (Number.isFinite(x) && Number.isFinite(y)) {
        points.push({ x, y });
      }
    }
  }
  return points.sort((a, b) => a.x - b.x);
}

/** The headline number of a sample list (`mean` or the latest sample). */
export function mainValue(
  points: readonly Point[],
  calc?: string,
): number | null {
  if (points.length === 0) {
    return null;
  }
  if (calc === 'mean') {
    return Math.floor(points.reduce((sum, p) => sum + p.y, 0) / points.length);
  }
  return points[points.length - 1].y;
}

function firstResult(details: WidgetDetails): WidgetResult | undefined {
  return details.targets?.[0]?.result?.[0];
}

function headline(details: WidgetDetails, def: PanelDef): string {
  const calc = details.options?.reduceOptions?.calcs?.[0];
  const value = mainValue(toPoints(firstResult(details)?.values), calc);
  return value === null ? NOT_AVAILABLE : formatUnit(value, def.unit);
}

/** Expands the Grafana-style `{{label}}` legend with the metric labels. */
export function legendLabel(
  metric: { [key: string]: string } | undefined,
  legend: string | undefined,
): string {
  const labels = metric ?? {};
  const text = (legend ?? '').replace(
    /\{\{\s*(\w+)\s*\}\}/g,
    (_, key: string) => labels[key] ?? '',
  );
  return text.trim() || Object.values(labels).join(' ') || 'value';
}

function targetSeries(
  target: ResultTarget,
): { label: string; points: Point[] }[] {
  return (target.result ?? []).map((r) => ({
    label: legendLabel(r.metric, target.legendFormat),
    points: toPoints(r.values),
  }));
}

function parseSeries(details: WidgetDetails, area: boolean): WidgetModel {
  const raw = (details.targets ?? []).flatMap(targetSeries);
  raw.sort((a, b) => a.label.localeCompare(b.label));
  const series = raw
    .filter((s) => s.points.length > 0)
    .map((s, i) => ({ ...s, color: colorAt(i) }));
  return { kind: 'series', series, area };
}

function lastOf(result: WidgetResult | undefined): number {
  return mainValue(toPoints(result?.values)) ?? 0;
}

function parseBars(details: WidgetDetails, def: PanelDef): WidgetModel {
  const results = details.targets?.[0]?.result ?? [];
  if (def.bins) {
    const bars = def.bins.map((bin) => ({
      label: bin.label,
      value: lastOf(results.find((r) => r.metric?.['range'] === bin.tag)),
    }));
    return { kind: 'bars', bars };
  }
  const bars = results.map((r) => ({
    label: legendLabel(r.metric, undefined),
    value: lastOf(r),
  }));
  return { kind: 'bars', bars };
}

function parsePie(details: WidgetDetails, def: PanelDef): WidgetModel {
  const slices = (details.targets ?? [])
    .flatMap((t) =>
      (t.result ?? []).map((r) => ({
        label: legendLabel(r.metric, t.legendFormat),
        value: lastOf(r),
      })),
    )
    .map((s, i) => ({ ...s, color: colorAt(i) }));
  return { kind: 'pie', slices, centre: headline(details, def) };
}

function parseSpark(details: WidgetDetails, def: PanelDef): WidgetModel {
  const points = toPoints(firstResult(details)?.values);
  return {
    kind: 'spark',
    text: headline(details, def),
    trend: points.map((p) => p.y),
  };
}

/** Reduces the payload of `GET /admin/info/widgets/{id}` to the model of the panel kind. */
export function parseWidget(
  details: WidgetDetails,
  def: PanelDef,
): WidgetModel {
  switch (def.kind) {
    case 'value':
      return { kind: 'value', text: headline(details, def) };
    case 'spark':
      return parseSpark(details, def);
    case 'line':
      return parseSeries(details, false);
    case 'area':
      return parseSeries(details, true);
    case 'bar':
      return parseBars(details, def);
    case 'pie':
      return parsePie(details, def);
    default:
      return EMPTY_MODEL;
  }
}

/** The single text a model shows when it is used as one line of a group card. */
export function modelText(model: WidgetModel): string {
  return model.kind === 'value' || model.kind === 'spark'
    ? model.text
    : NOT_AVAILABLE;
}
