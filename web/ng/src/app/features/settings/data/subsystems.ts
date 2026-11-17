/** One configuration section (tab) of the settings screen. */
export interface SubsystemDef {
  /** Server-side subsystem name; also the route segment and the `/configs/{name}` path value. */
  readonly id: string;
  readonly label: string;
  readonly icon: string;
  /** Webhook sections list named endpoints instead of one key/value form. */
  readonly webhooks: boolean;
  readonly description: string;
}

/** The nine sections of the React console, in tab order. */
export const SUBSYSTEMS: readonly SubsystemDef[] = [
  {
    id: 'region',
    label: 'Region',
    icon: 'public',
    webhooks: false,
    description: 'Name of the location of the server, reported to S3 clients.',
  },
  {
    id: 'compression',
    label: 'Compression',
    icon: 'compress',
    webhooks: false,
    description:
      'Extensions and MIME types of the objects that are compressed on write.',
  },
  {
    id: 'api',
    label: 'API',
    icon: 'code',
    webhooks: false,
    description:
      'Request limits, CORS origins and replication workers of the S3 API.',
  },
  {
    id: 'heal',
    label: 'Heal',
    icon: 'healing',
    webhooks: false,
    description:
      'Throttling and bitrot scanning of the background healing of objects.',
  },
  {
    id: 'scanner',
    label: 'Scanner',
    icon: 'find_replace',
    webhooks: false,
    description:
      'Pace of the background data scanner (usage, lifecycle, healing triggers).',
  },
  {
    id: 'etcd',
    label: 'Etcd',
    icon: 'vpn_key',
    webhooks: false,
    description:
      'Etcd endpoints used to share bucket DNS records and IAM between clusters.',
  },
  {
    id: 'logger_webhook',
    label: 'Logger Webhook',
    icon: 'terminal',
    webhooks: true,
    description: 'HTTP endpoints that receive the server logs.',
  },
  {
    id: 'audit_webhook',
    label: 'Audit Webhook',
    icon: 'pending_actions',
    webhooks: true,
    description:
      'HTTP endpoints that receive an audit entry for every request.',
  },
  {
    id: 'audit_kafka',
    label: 'Audit Kafka',
    icon: 'receipt_long',
    webhooks: false,
    description:
      'Kafka brokers and topic that receive an audit entry for every request.',
  },
];

/** The region is not part of the server subsystem list, so it is always shown. */
export const ALWAYS_AVAILABLE: readonly string[] = ['region'];

/** Subsystems the server may list but this console does not support (React: cache). */
export const IGNORED_SUBSYSTEMS: readonly string[] = ['cache'];

export function findSubsystem(id: string): SubsystemDef | undefined {
  return SUBSYSTEMS.find((subsystem) => subsystem.id === id);
}

/** Sections to show as tabs; every section when the server list is unknown (empty). */
export function availableSubsystems(
  serverList: readonly string[],
): readonly SubsystemDef[] {
  return SUBSYSTEMS.filter(
    (subsystem) =>
      serverList.length === 0 ||
      ALWAYS_AVAILABLE.includes(subsystem.id) ||
      serverList.includes(subsystem.id),
  );
}
