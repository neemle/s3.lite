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
import { AdminInfoResponse } from '../../../api/models/admin-info-response';
import { ServerProperties } from '../../../api/models/server-properties';
import { formatBytes, formatNumber } from './format';

export interface Counter {
  readonly label: string;
  readonly value: string;
  readonly detail: string;
}

/** Servers sorted by endpoint, as the React basic dashboard lists them. */
export function sortedServers(info: AdminInfoResponse): ServerProperties[] {
  return [...(info.servers ?? [])].sort((a, b) =>
    (a.endpoint ?? '')
      .toLowerCase()
      .localeCompare((b.endpoint ?? '').toLowerCase()),
  );
}

function countBy(
  values: readonly (string | undefined)[],
  state: string,
): number {
  return values.filter((v) => v === state).length;
}

/** The headline cards: usage, buckets, objects, servers and drives online/offline. */
export function summarize(info: AdminInfoResponse): Counter[] {
  const servers = info.servers ?? [];
  const drives = servers.flatMap((s) => s.drives ?? []);
  const serversOn = countBy(
    servers.map((s) => s.state),
    'online',
  );
  const drivesOn = countBy(
    drives.map((d) => d.state),
    'ok',
  );
  return [
    {
      label: 'Usage',
      value: formatBytes(info.usage ?? 0),
      detail: 'reported usage',
    },
    { label: 'Buckets', value: formatNumber(info.buckets ?? 0), detail: '' },
    { label: 'Objects', value: formatNumber(info.objects ?? 0), detail: '' },
    {
      label: 'Servers',
      value: `${serversOn} online`,
      detail: `${servers.length - serversOn} offline`,
    },
    {
      label: 'Drives',
      value: `${drivesOn} online`,
      detail: `${drives.length - drivesOn} offline`,
    },
  ];
}
