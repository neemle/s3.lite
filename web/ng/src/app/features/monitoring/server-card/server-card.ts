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
