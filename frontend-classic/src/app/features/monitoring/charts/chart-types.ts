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
export interface Point {
  /** Epoch seconds. */
  readonly x: number;
  readonly y: number;
}

export interface LineSeries {
  readonly label: string;
  readonly color: string;
  readonly points: readonly Point[];
}

export interface BarDatum {
  readonly label: string;
  readonly value: number;
}

export interface Slice {
  readonly label: string;
  readonly value: number;
  readonly color: string;
}

export type ValueFormatter = (value: number) => string;

/** Categorical palette that stays readable on the light and dark surfaces. */
export const CHART_COLORS: readonly string[] = [
  '#2781b0',
  '#18bf42',
  '#ffab0f',
  '#c83b51',
  '#8a63d2',
  '#17a2b8',
  '#e0699a',
  '#7f8c8d',
];

export function colorAt(index: number): string {
  return CHART_COLORS[index % CHART_COLORS.length];
}
