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
