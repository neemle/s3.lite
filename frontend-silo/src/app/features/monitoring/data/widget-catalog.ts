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
import { UnitKind } from './format';

export type PanelKind =
  'value' | 'spark' | 'line' | 'area' | 'bar' | 'pie' | 'group';

export interface Bin {
  readonly tag: string;
  readonly label: string;
}

/** One dashboard widget: which swagger widget id feeds it and how it is drawn. */
export interface PanelDef {
  readonly id: number;
  readonly title: string;
  readonly kind: PanelKind;
  readonly unit: UnitKind;
  /** Fixed buckets of a bar chart (Prometheus `range` label -> display text). */
  readonly bins?: readonly Bin[];
  /** Sub-widgets of a `group` card, each shown as one labelled value. */
  readonly parts?: readonly PanelDef[];
}

export type DashboardTab = 'usage' | 'traffic' | 'resources';

/** A layout row lists widget ids; the row grid has one column per id. */
export type LayoutRow = readonly number[];

function def(
  id: number,
  title: string,
  kind: PanelKind,
  unit: UnitKind = 'number',
): PanelDef {
  return { id, title, kind, unit };
}

const SIZE_BINS: readonly Bin[] = [
  { tag: 'LESS_THAN_1024_B', label: 'Less than 1024B' },
  { tag: 'BETWEEN_1024_B_AND_1_MB', label: 'Between 1024B and 1MB' },
  { tag: 'BETWEEN_1_MB_AND_10_MB', label: 'Between 1MB and 10MB' },
  { tag: 'BETWEEN_10_MB_AND_64_MB', label: 'Between 10MB and 64MB' },
  { tag: 'BETWEEN_64_MB_AND_128_MB', label: 'Between 64MB and 128MB' },
  { tag: 'BETWEEN_128_MB_AND_512_MB', label: 'Between 128MB and 512MB' },
  { tag: 'GREATER_THAN_512_MB', label: 'Greater than 512MB' },
];

function group(
  id: number,
  title: string,
  parts: readonly PanelDef[],
): PanelDef {
  return { id, title, kind: 'group', unit: 'number', parts };
}

/** Port of the React `panelsConfiguration` (the widgets that appear in a layout). */
const PANELS: readonly PanelDef[] = [
  def(1, 'Uptime', 'value', 'seconds'),
  def(50, 'Capacity', 'pie', 'bytes'),
  def(68, 'Data Usage Growth', 'area', 'bytes'),
  { ...def(52, 'Object size distribution', 'bar'), bins: SIZE_BINS },
  def(66, 'Buckets', 'spark'),
  def(44, 'Objects', 'spark'),
  def(63, 'API Data Received Rate', 'line', 'bytes'),
  def(77, 'Node CPU Usage', 'line'),
  def(60, 'API Request Rate', 'line'),
  def(70, 'API Data Sent Rate', 'line', 'bytes'),
  def(17, 'Internode Data Transfer', 'line', 'bytes'),
  def(73, 'Node IO', 'line', 'bytes'),
  def(80, 'Time Since Last Heal Activity', 'value', 'nanoseconds'),
  def(81, 'Time Since Last Scan Activity', 'value', 'nanoseconds'),
  def(71, 'API Request Error Rate', 'line'),
  def(76, 'Node Memory Usage', 'line', 'bytes'),
  def(74, 'Drive Used Capacity', 'line', 'bytes'),
  def(82, 'Drives Free Inodes', 'line'),
  def(11, 'Node Syscalls', 'line'),
  def(8, 'Node File Descriptors', 'line'),
  group(500, 'Servers', [
    def(53, 'Online', 'value'),
    def(69, 'Offline', 'value'),
  ]),
  group(501, 'Drives', [
    def(9, 'Online', 'value'),
    def(78, 'Offline', 'value'),
  ]),
  group(502, 'Network', [
    def(65, 'Upload', 'value', 'bytes'),
    def(64, 'Download', 'value', 'bytes'),
  ]),
];

const BY_ID = new Map(PANELS.map((panel) => [panel.id, panel]));

export function panelById(id: number): PanelDef | undefined {
  return BY_ID.get(id);
}

/** Row layout of every Prometheus tab (React `LayoutUtil`). */
export const TAB_LAYOUT: Record<DashboardTab, readonly LayoutRow[]> = {
  usage: [
    [66, 44, 500, 501],
    [50, 502],
    [80, 81, 1],
    [68, 52],
    [63, 70],
  ],
  traffic: [
    [60, 71],
    [17, 73],
  ],
  resources: [[76, 77]],
};

/** Extra rows shown under "Advanced" on the resources tab. */
export const ADVANCED_RESOURCES: readonly LayoutRow[] = [
  [82, 74],
  [11, 8],
];
