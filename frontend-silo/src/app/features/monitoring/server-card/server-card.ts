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
import { MatProgressBar } from '@angular/material/progress-bar';
import { ServerDrives } from '../../../api/models/server-drives';
import { ServerProperties } from '../../../api/models/server-properties';
import { formatBytes, formatDuration } from '../data/format';

interface DriveRow {
  readonly key: string;
  readonly path: string;
  readonly state: string;
  readonly healing: boolean;
  readonly used: string;
  readonly total: string;
  readonly percent: number;
}

function toRow(drive: ServerDrives, index: number): DriveRow {
  const total = drive.totalSpace ?? 0;
  const used = drive.usedSpace ?? 0;
  return {
    key: drive.uuid || `${drive.endpoint}-${index}`,
    path: drive.drivePath || drive.endpoint || '-',
    state: drive.state ?? 'unknown',
    healing: !!drive.healing,
    used: formatBytes(used),
    total: formatBytes(total),
    percent: total > 0 ? Math.min((used / total) * 100, 100) : 0,
  };
}

/** One server of the deployment with its drives (React `ServerInfoItem` + `DriveInfoItem`). */
@Component({
  selector: 'app-server-card',
  imports: [MatProgressBar],
  templateUrl: './server-card.html',
  styleUrl: './server-card.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class ServerCard {
  readonly server = input.required<ServerProperties>();

  protected readonly online = computed(() => this.server().state === 'online');
  protected readonly uptime = computed(() =>
    formatDuration(this.server().uptime ?? 0),
  );
  protected readonly drives = computed(() =>
    (this.server().drives ?? []).map(toRow),
  );
}
