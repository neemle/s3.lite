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
  signal,
} from '@angular/core';
import { formatClock, formatNumber } from '../../data/format';
import {
  LINE_FRAME,
  areaPath,
  distinctXs,
  domainOf,
  linePath,
  nearestX,
  niceTicks,
  scaleX,
  scaleY,
} from '../chart-scale';
import { LineSeries, ValueFormatter } from '../chart-types';

interface TipRow {
  readonly label: string;
  readonly color: string;
  readonly text: string;
}

/** Multi-series time chart drawn with plain SVG (lines, optional area fill, hover read-out). */
@Component({
  selector: 'app-line-chart',
  templateUrl: './line-chart.html',
  styleUrl: './line-chart.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class LineChart {
  readonly series = input.required<readonly LineSeries[]>();
  readonly area = input(false);
  readonly formatY = input<ValueFormatter>(formatNumber);

  protected readonly frame = LINE_FRAME;
  protected readonly viewBox = `0 0 ${LINE_FRAME.width} ${LINE_FRAME.height}`;
  protected readonly hoverX = signal<number | null>(null);

  private readonly domain = computed(() => domainOf(this.series()));
  private readonly xs = computed(() => distinctXs(this.series()));

  protected readonly paths = computed(() =>
    this.series().map((s) => ({
      color: s.color,
      line: linePath(this.frame, this.domain(), s.points),
      fill: this.area() ? areaPath(this.frame, this.domain(), s.points) : '',
    })),
  );

  protected readonly yTicks = computed(() => {
    const domain = this.domain();
    return niceTicks(domain.yMax).map((value) => ({
      y: scaleY(this.frame, domain, value),
      label: this.formatY()(value),
    }));
  });

  protected readonly xTicks = computed(() => {
    const domain = this.domain();
    const steps = 4;
    return Array.from({ length: steps + 1 }, (_, i) => {
      const x = domain.xMin + ((domain.xMax - domain.xMin) * i) / steps;
      return { x: scaleX(this.frame, domain, x), label: formatClock(x) };
    });
  });

  protected readonly cursor = computed(() => {
    const x = this.hoverX();
    return x === null ? null : scaleX(this.frame, this.domain(), x);
  });

  protected readonly flip = computed(
    () => (this.cursor() ?? 0) > this.frame.width / 2,
  );

  protected readonly tip = computed<readonly TipRow[]>(() => {
    const x = this.hoverX();
    if (x === null) {
      return [];
    }
    return this.series().flatMap((s) => {
      const point = s.points.find((p) => p.x === x);
      const text = point ? this.formatY()(point.y) : null;
      return text === null ? [] : [{ label: s.label, color: s.color, text }];
    });
  });

  protected readonly tipTime = computed(() => {
    const x = this.hoverX();
    return x === null ? '' : formatClock(x);
  });

  protected move(event: PointerEvent): void {
    const svg = event.currentTarget as SVGElement;
    const rect = svg.getBoundingClientRect();
    const svgX = ((event.clientX - rect.left) / rect.width) * this.frame.width;
    const domain = this.domain();
    const inner = this.frame.width - this.frame.left - this.frame.right;
    const ratio = (svgX - this.frame.left) / inner;
    const target = domain.xMin + ratio * (domain.xMax - domain.xMin);
    this.hoverX.set(nearestX(this.xs(), target));
  }

  protected leave(): void {
    this.hoverX.set(null);
  }
}
