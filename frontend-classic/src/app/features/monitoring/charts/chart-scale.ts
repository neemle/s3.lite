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
import { LineSeries, Point } from './chart-types';

export interface Frame {
  readonly width: number;
  readonly height: number;
  readonly left: number;
  readonly right: number;
  readonly top: number;
  readonly bottom: number;
}

export const LINE_FRAME: Frame = {
  width: 640,
  height: 240,
  left: 64,
  right: 12,
  top: 12,
  bottom: 26,
};

export interface Domain {
  readonly xMin: number;
  readonly xMax: number;
  readonly yMax: number;
}

export interface Tick {
  readonly pos: number;
  readonly value: number;
}

/** Bounds of every point; the y axis always starts at zero. */
export function domainOf(series: readonly LineSeries[]): Domain {
  const points = series.flatMap((s) => s.points);
  if (points.length === 0) {
    return { xMin: 0, xMax: 1, yMax: 1 };
  }
  const xs = points.map((p) => p.x);
  const yMax = Math.max(...points.map((p) => p.y), 0);
  return { xMin: Math.min(...xs), xMax: Math.max(...xs), yMax: yMax || 1 };
}

export function scaleX(frame: Frame, domain: Domain, x: number): number {
  const span = domain.xMax - domain.xMin || 1;
  const inner = frame.width - frame.left - frame.right;
  return frame.left + ((x - domain.xMin) / span) * inner;
}

export function scaleY(frame: Frame, domain: Domain, y: number): number {
  const inner = frame.height - frame.top - frame.bottom;
  return frame.top + inner - (y / domain.yMax) * inner;
}

export function linePath(
  frame: Frame,
  domain: Domain,
  points: readonly Point[],
): string {
  return points
    .map((p, i) => {
      const cmd = i === 0 ? 'M' : 'L';
      return `${cmd}${scaleX(frame, domain, p.x).toFixed(1)},${scaleY(frame, domain, p.y).toFixed(1)}`;
    })
    .join(' ');
}

export function areaPath(
  frame: Frame,
  domain: Domain,
  points: readonly Point[],
): string {
  if (points.length === 0) {
    return '';
  }
  const base = scaleY(frame, domain, 0).toFixed(1);
  const first = scaleX(frame, domain, points[0].x).toFixed(1);
  const last = scaleX(frame, domain, points[points.length - 1].x).toFixed(1);
  return `${linePath(frame, domain, points)} L${last},${base} L${first},${base} Z`;
}

/** Evenly spaced tick values from 0 to `max` on a 1/2/5 grid. */
export function niceTicks(max: number, count = 4): number[] {
  const rough = max / count;
  const magnitude = 10 ** Math.floor(Math.log10(rough || 1));
  const factor = [1, 2, 5, 10].find((f) => f * magnitude >= rough) ?? 10;
  const step = factor * magnitude;
  const ticks: number[] = [];
  for (let v = 0; v <= max + step * 0.01; v += step) {
    ticks.push(v);
  }
  return ticks;
}

/** Sorted distinct x values of all series, used for hover lookups. */
export function distinctXs(series: readonly LineSeries[]): number[] {
  const set = new Set(series.flatMap((s) => s.points.map((p) => p.x)));
  return [...set].sort((a, b) => a - b);
}

/** Closest x to `target` in the sorted list. */
export function nearestX(xs: readonly number[], target: number): number | null {
  if (xs.length === 0) {
    return null;
  }
  return xs.reduce((best, x) =>
    Math.abs(x - target) < Math.abs(best - target) ? x : best,
  );
}
