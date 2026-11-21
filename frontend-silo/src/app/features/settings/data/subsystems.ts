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
