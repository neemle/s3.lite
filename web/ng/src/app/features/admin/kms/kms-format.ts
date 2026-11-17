import { KmsMetricsResponse } from '../../../api/models/kms-metrics-response';

const UNITS = ['B', 'KiB', 'MiB', 'GiB', 'TiB'] as const;

/** 1536 -> "1.5 KiB". */
export function formatSize(bytes: number): string {
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < UNITS.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value.toFixed(unit === 0 ? 0 : 1)} ${UNITS[unit]}`;
}

/** Seconds to "2d 3h 4m". */
export function formatUptime(seconds: number): string {
  const days = Math.floor(seconds / 86400);
  const hours = Math.floor((seconds % 86400) / 3600);
  const minutes = Math.floor((seconds % 3600) / 60);
  const parts = [`${days}d`, `${hours}h`, `${minutes}m`];
  return parts.filter((part) => !part.startsWith('0')).join(' ') || '0m';
}

/** The histogram reports nanoseconds. */
export function formatLatency(nanoseconds: number | undefined): string {
  return `${(nanoseconds ?? 0) / 1_000_000} ms`;
}

export interface MetricTile {
  readonly label: string;
  readonly value: string;
}

export interface LatencyBar {
  readonly label: string;
  readonly total: number;
  /** Bar length, 0-100. */
  readonly percent: number;
}

export function requestTiles(m: KmsMetricsResponse): MetricTile[] {
  return [
    { label: 'Success', value: String(m.requestOK) },
    { label: 'Failures', value: String(m.requestFail) },
    { label: 'Errors', value: String(m.requestErr) },
    { label: 'Active', value: String(m.requestActive) },
  ];
}

export function systemTiles(m: KmsMetricsResponse): MetricTile[] {
  return [
    { label: 'Uptime', value: formatUptime(m.uptime) },
    { label: 'CPUs', value: `${m.usableCPUs} / ${m.cpus}` },
    { label: 'Threads', value: String(m.threads) },
    { label: 'Heap allocated', value: formatSize(m.heapAlloc) },
    { label: 'Stack allocated', value: formatSize(m.stackAlloc) },
    { label: 'Audit events', value: String(m.auditEvents) },
    { label: 'Error events', value: String(m.errorEvents) },
  ];
}

export function latencyBars(m: KmsMetricsResponse): LatencyBar[] {
  const max = Math.max(1, ...m.latencyHistogram.map((h) => h.total ?? 0));
  return m.latencyHistogram.map((h) => ({
    label: formatLatency(h.duration),
    total: h.total ?? 0,
    percent: ((h.total ?? 0) / max) * 100,
  }));
}
