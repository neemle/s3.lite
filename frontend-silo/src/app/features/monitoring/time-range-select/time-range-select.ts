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
import { ChangeDetectionStrategy, Component, model } from '@angular/core';
import {
  MatButtonToggle,
  MatButtonToggleGroup,
} from '@angular/material/button-toggle';

export interface RangePreset {
  readonly label: string;
  readonly seconds: number;
}

export const RANGE_PRESETS: readonly RangePreset[] = [
  { label: '15m', seconds: 15 * 60 },
  { label: '1h', seconds: 3600 },
  { label: '6h', seconds: 6 * 3600 },
  { label: '24h', seconds: 24 * 3600 },
  { label: '7d', seconds: 7 * 24 * 3600 },
];

export const DEFAULT_SPAN_SECONDS = 3600;

/** Relative time range ("last N") of the metrics charts; replaces the React date-range picker. */
@Component({
  selector: 'app-time-range-select',
  imports: [MatButtonToggle, MatButtonToggleGroup],
  templateUrl: './time-range-select.html',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class TimeRangeSelect {
  /** Selected span in seconds. */
  readonly span = model(DEFAULT_SPAN_SECONDS);
  protected readonly presets = RANGE_PRESETS;
}
