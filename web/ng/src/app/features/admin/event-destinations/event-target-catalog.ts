export type TargetCategory = 'database' | 'queue' | 'functions';

export interface TargetDef {
  /** Server config subsystem, also the `:service` route param. */
  readonly configKey: string;
  readonly title: string;
  readonly category: TargetCategory;
  readonly icon: string;
}

export const TARGETS: readonly TargetDef[] = [
  {
    configKey: 'notify_postgres',
    title: 'PostgreSQL',
    category: 'database',
    icon: 'storage',
  },
  {
    configKey: 'notify_mysql',
    title: 'MySQL',
    category: 'database',
    icon: 'storage',
  },
  {
    configKey: 'notify_elasticsearch',
    title: 'Elasticsearch',
    category: 'database',
    icon: 'search',
  },
  {
    configKey: 'notify_kafka',
    title: 'Kafka',
    category: 'queue',
    icon: 'queue',
  },
  { configKey: 'notify_amqp', title: 'AMQP', category: 'queue', icon: 'queue' },
  {
    configKey: 'notify_mqtt',
    title: 'MQTT',
    category: 'queue',
    icon: 'sensors',
  },
  {
    configKey: 'notify_redis',
    title: 'Redis',
    category: 'queue',
    icon: 'memory',
  },
  {
    configKey: 'notify_nats',
    title: 'NATS',
    category: 'queue',
    icon: 'swap_horiz',
  },
  { configKey: 'notify_nsq', title: 'NSQ', category: 'queue', icon: 'queue' },
  {
    configKey: 'notify_webhook',
    title: 'Webhook',
    category: 'functions',
    icon: 'webhook',
  },
];

/** Service names as the endpoint list reports them (`postgresql` differs from the config key). */
const SERVICE_ALIASES: Readonly<Record<string, string>> = {
  postgresql: 'notify_postgres',
};

export function targetByConfigKey(configKey: string): TargetDef | undefined {
  return TARGETS.find((target) => target.configKey === configKey);
}

/** Config subsystem of a service reported by `NotificationEndpointList`. */
export function configKeyForService(service: string): string {
  return SERVICE_ALIASES[service] ?? `notify_${service}`;
}
