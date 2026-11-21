import { DataUsage, DriveInfo } from '../core/admin.service';
import { MessageKey } from '../core/i18n';

/**
 * The ranges of sizes the server counts objects in, smallest first, with the name the server gives each. The server also
 * counts one range that holds several of these (1 KiB to 1 MiB); it is left out so that nothing is counted twice.
 */
export const SIZE_RANGES: { key: string; label: MessageKey }[] = [
  { key: 'LESS_THAN_1024_B', label: 'size.lt1k' },
  { key: 'BETWEEN_1024_B_AND_64_KB', label: 'size.1k64k' },
  { key: 'BETWEEN_64_KB_AND_256_KB', label: 'size.64k256k' },
  { key: 'BETWEEN_256_KB_AND_512_KB', label: 'size.256k512k' },
  { key: 'BETWEEN_512_KB_AND_1_MB', label: 'size.512k1m' },
  { key: 'BETWEEN_1_MB_AND_10_MB', label: 'size.1m10m' },
  { key: 'BETWEEN_10_MB_AND_64_MB', label: 'size.10m64m' },
  { key: 'BETWEEN_64_MB_AND_128_MB', label: 'size.64m128m' },
  { key: 'BETWEEN_128_MB_AND_512_MB', label: 'size.128m512m' },
  { key: 'GREATER_THAN_512_MB', label: 'size.gt512m' },
];

/** The number of objects in each range of sizes, over all the buckets. */
export function sizeDistribution(usage: DataUsage | null): { label: MessageKey; value: number }[] {
  const buckets = Object.values(usage?.bucketsUsageInfo ?? {});
  return SIZE_RANGES.map((range) => ({ label: range.label, value: buckets.reduce((sum, bucket) => sum + (bucket.objectsSizesHistogram?.[range.key] ?? 0), 0) }));
}

/** How full a drive is, from 0 to 100. */
export function driveFill(drive: DriveInfo): number {
  return drive.totalspace > 0 ? Math.min(100, Math.max(0, Math.round(((drive.totalspace - drive.availspace) / drive.totalspace) * 100))) : 0;
}

/** `ok` for a working drive, `warn` when it is nearly full, `bad` when it does not work. */
export function driveHealth(drive: DriveInfo): 'ok' | 'warn' | 'bad' {
  if (drive.state !== 'ok') {
    return 'bad';
  }
  return driveFill(drive) >= 90 ? 'warn' : 'ok';
}

/** The drives of every server, grouped by the pool and the erasure set they belong to. */
export function groupDrives(servers: { endpoint: string; drives?: DriveInfo[] }[]): { pool: number; set: number; drives: (DriveInfo & { server: string })[] }[] {
  const groups = new Map<string, { pool: number; set: number; drives: (DriveInfo & { server: string })[] }>();
  for (const server of servers) {
    for (const drive of server.drives ?? []) {
      const pool = drive.pool_index ?? 0;
      const set = drive.set_index ?? 0;
      const key = `${pool}/${set}`;
      const group = groups.get(key) ?? { pool, set, drives: [] };
      group.drives.push({ ...drive, server: server.endpoint });
      groups.set(key, group);
    }
  }
  return [...groups.values()]
    .sort((a, b) => a.pool - b.pool || a.set - b.set)
    .map((group) => ({ ...group, drives: group.drives.sort((a, b) => (a.disk_index ?? 0) - (b.disk_index ?? 0)) }));
}
