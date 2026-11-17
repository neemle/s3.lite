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
