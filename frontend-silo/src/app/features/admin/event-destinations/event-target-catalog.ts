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
