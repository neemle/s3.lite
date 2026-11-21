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
export type FieldKind =
  'text' | 'password' | 'number' | 'switch' | 'csv' | 'comment';

/** One key of a subsystem; the settings form is generated from these definitions. */
export interface FieldDef {
  readonly name: string;
  readonly label: string;
  readonly tooltip: string;
  readonly kind: FieldKind;
  readonly required?: boolean;
  readonly placeholder?: string;
  /** A switch that is on while the server has no value (audit_kafka `enable`). */
  readonly defaultOn?: boolean;
}

const COMMENT: FieldDef = {
  name: 'comment',
  label: 'Comment',
  tooltip: 'You can add a comment to this setting',
  kind: 'comment',
  placeholder: 'Enter custom notes if any',
};

const REGION: readonly FieldDef[] = [
  {
    name: 'name',
    label: 'Server Location',
    tooltip: 'Name of the location of the server e.g. "us-west-rack2"',
    kind: 'text',
    required: true,
    placeholder: 'e.g. us-west-rack-2',
  },
  COMMENT,
];

const COMPRESSION: readonly FieldDef[] = [
  {
    name: 'extensions',
    label: 'Extensions',
    tooltip: 'Extensions to compress e.g. ".txt", ".log" or ".csv"',
    kind: 'csv',
    placeholder: 'Enter an Extension',
  },
  {
    name: 'mime_types',
    label: 'Mime Types',
    tooltip:
      'Mime types e.g. "text/*", "application/json" or "application/xml"',
    kind: 'csv',
    placeholder: 'Enter a Mime Type',
  },
];

const API: readonly FieldDef[] = [
  {
    name: 'requests_max',
    label: 'Requests Max',
    tooltip: "Maximum number of concurrent requests, e.g. '1600'",
    kind: 'number',
    placeholder: 'Enter Requests Max',
  },
  {
    name: 'cors_allow_origin',
    label: 'Cors Allow Origin',
    tooltip: 'List of origins allowed for CORS requests',
    kind: 'csv',
    placeholder: 'Enter allowed origin e.g. https://example.com',
  },
  {
    name: 'replication_workers',
    label: 'Replication Workers',
    tooltip: 'Number of replication workers, defaults to 100',
    kind: 'number',
    placeholder: 'Enter Replication Workers',
  },
  {
    name: 'replication_failed_workers',
    label: 'Replication Failed Workers',
    tooltip:
      'Number of replication workers for recently failed replicas, defaults to 4',
    kind: 'number',
    placeholder: 'Enter Replication Failed Workers',
  },
];

const HEAL: readonly FieldDef[] = [
  {
    name: 'bitrotscan',
    label: 'Bitrot Scan',
    tooltip:
      'Perform bitrot scan on disks when checking objects during scanner',
    kind: 'switch',
  },
  {
    name: 'max_sleep',
    label: 'Max Sleep',
    tooltip:
      'Maximum sleep duration between objects to slow down heal operation, e.g. 2s',
    kind: 'text',
    placeholder: 'Enter Max Sleep Duration',
  },
  {
    name: 'max_io',
    label: 'Max IO',
    tooltip:
      'Maximum IO requests allowed between objects to slow down heal operation, e.g. 3',
    kind: 'number',
    placeholder: 'Enter Max IO',
  },
];

const SCANNER: readonly FieldDef[] = [
  {
    name: 'delay',
    label: 'Delay Multiplier',
    tooltip: "Scanner delay multiplier, defaults to '10.0'",
    kind: 'number',
    placeholder: 'Enter Delay',
  },
  {
    name: 'max_wait',
    label: 'Max Wait',
    tooltip: "Maximum wait time between operations, defaults to '15s'",
    kind: 'text',
    placeholder: 'Enter Max Wait',
  },
  {
    name: 'cycle',
    label: 'Cycle',
    tooltip: "Time duration between scanner cycles, defaults to '1m'",
    kind: 'text',
    placeholder: 'Enter Cycle',
  },
];

const ETCD: readonly FieldDef[] = [
  {
    name: 'endpoints',
    label: 'Endpoints',
    tooltip: 'List of etcd endpoints e.g. "http://localhost:2379"',
    kind: 'csv',
    required: true,
    placeholder: 'Enter Endpoint',
  },
  {
    name: 'path_prefix',
    label: 'Path Prefix',
    tooltip: 'Namespace prefix to isolate tenants e.g. "customer1/"',
    kind: 'text',
    placeholder: 'Enter Path Prefix',
  },
  {
    name: 'coredns_path',
    label: 'Coredns Path',
    tooltip: 'Shared bucket DNS records, default is "/skydns"',
    kind: 'text',
    placeholder: 'Enter Coredns Path',
  },
  {
    name: 'client_cert',
    label: 'Client Cert',
    tooltip: 'Client cert for mTLS authentication',
    kind: 'text',
    placeholder: 'Enter Client Cert',
  },
  {
    name: 'client_cert_key',
    label: 'Client Cert Key',
    tooltip: 'Client cert key for mTLS authentication',
    kind: 'text',
    placeholder: 'Enter Client Cert Key',
  },
  COMMENT,
];

function kafkaSwitch(name: string, label: string, tooltip: string): FieldDef {
  return { name, label, tooltip, kind: 'switch' };
}

function kafkaText(name: string, label: string, tooltip: string): FieldDef {
  return { name, label, tooltip, kind: 'text', placeholder: `Enter ${label}` };
}

const AUDIT_KAFKA: readonly FieldDef[] = [
  {
    ...kafkaSwitch('enable', 'Enable', 'Enable audit_kafka target'),
    defaultOn: true,
  },
  {
    name: 'brokers',
    label: 'Brokers',
    tooltip: 'List of Kafka brokers',
    kind: 'csv',
    required: true,
    placeholder: 'Enter Kafka Broker',
  },
  kafkaText('topic', 'Topic', 'Kafka topic used for audit entries'),
  kafkaSwitch(
    'sasl',
    'Use SASL',
    'Enable SASL (Simple Authentication and Security Layer)',
  ),
  kafkaText(
    'sasl_username',
    'SASL Username',
    'Username for SASL/PLAIN or SASL/SCRAM',
  ),
  {
    name: 'sasl_password',
    label: 'SASL Password',
    tooltip: 'Password for SASL/PLAIN or SASL/SCRAM authentication',
    kind: 'password',
    placeholder: 'Enter SASL Password',
  },
  kafkaText(
    'sasl_mechanism',
    'SASL Mechanism',
    'SASL authentication mechanism',
  ),
  kafkaSwitch('tls', 'Use TLS', 'Enable TLS (Transport Layer Security)'),
  kafkaSwitch(
    'tls_skip_verify',
    'Skip TLS Verification',
    'Trust server TLS without verification',
  ),
  kafkaText(
    'client_tls_cert',
    'Client Cert',
    'Client cert for mTLS authentication',
  ),
  kafkaText(
    'client_tls_key',
    'Client Cert Key',
    'Client cert key for mTLS authentication',
  ),
  kafkaText(
    'tls_client_auth',
    'TLS Client Auth',
    "The Kafka server's policy for TLS client authorization",
  ),
  kafkaText('version', 'Version', 'Specify the version of the Kafka cluster'),
];

/** Form fields per subsystem id. Webhook subsystems have none (named endpoint list instead). */
export const FIELDS: Readonly<Record<string, readonly FieldDef[]>> = {
  region: REGION,
  compression: COMPRESSION,
  api: API,
  heal: HEAL,
  scanner: SCANNER,
  etcd: ETCD,
  audit_kafka: AUDIT_KAFKA,
};
