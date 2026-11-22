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
export type FieldKind = 'text' | 'number' | 'switch' | 'select' | 'comment';

export interface FieldDef {
  readonly name: string;
  readonly label: string;
  readonly tooltip: string;
  readonly kind: FieldKind;
  readonly required: boolean;
  readonly options?: readonly string[];
  readonly secret?: boolean;
}

function text(
  name: string,
  label: string,
  tooltip: string,
  required = false,
): FieldDef {
  return { name, label, tooltip, kind: 'text', required };
}

function secret(name: string, label: string, tooltip: string): FieldDef {
  return { ...text(name, label, tooltip), secret: true };
}

function number(name: string, label: string, tooltip: string): FieldDef {
  return { name, label, tooltip, kind: 'number', required: false };
}

function onOff(name: string, label: string, tooltip: string): FieldDef {
  return { name, label, tooltip, kind: 'switch', required: false };
}

const FORMAT: FieldDef = {
  name: 'format',
  label: 'Format',
  kind: 'select',
  required: true,
  options: ['namespace', 'access'],
  tooltip:
    "'namespace' reflects current bucket/object list and 'access' reflects a journal of object " +
    "operations, defaults to 'namespace'",
};

const COMMENT: FieldDef = {
  name: 'comment',
  label: 'Comment',
  tooltip: 'Custom notes, if any',
  kind: 'comment',
  required: false,
};

const COMMON: readonly FieldDef[] = [
  text(
    'queue_dir',
    'Queue Directory',
    "Staging directory for undelivered messages e.g. '/home/events'",
  ),
  number(
    'queue_limit',
    'Queue Limit',
    "Maximum limit for undelivered messages, defaults to '10000'",
  ),
  COMMENT,
];

const TLS: readonly FieldDef[] = [
  onOff('tls', 'TLS', "Set to 'on' to enable TLS"),
  onOff(
    'tls_skip_verify',
    'TLS skip verify',
    'Trust server TLS without verification (default: verify)',
  ),
];

const DATABASE: readonly FieldDef[] = [
  text(
    'table',
    'Table',
    'DB table name to store/update events, table is auto-created',
    true,
  ),
  FORMAT,
  number(
    'max_open_connections',
    'Max open connections',
    "Maximum number of open connections to the database, defaults to '2'",
  ),
  ...COMMON,
];

const KAFKA: readonly FieldDef[] = [
  text(
    'brokers',
    'Brokers',
    'Comma separated list of Kafka broker addresses',
    true,
  ),
  text('topic', 'Topic', 'Kafka topic used for bucket notifications'),
  text(
    'sasl_username',
    'SASL Username',
    'Username for SASL/PLAIN or SASL/SCRAM authentication',
  ),
  secret(
    'sasl_password',
    'SASL Password',
    'Password for SASL/PLAIN or SASL/SCRAM authentication',
  ),
  text(
    'sasl_mechanism',
    'SASL Mechanism',
    "SASL authentication mechanism, default 'PLAIN'",
  ),
  text(
    'tls_client_auth',
    'TLS Client Auth',
    "Client Auth determines the Kafka server's TLS policy",
  ),
  onOff('sasl', 'SASL', "Set to 'on' to enable SASL authentication"),
  ...TLS,
  text(
    'client_tls_cert',
    'Client TLS cert',
    'Path to client certificate for mTLS authorization',
  ),
  text(
    'client_tls_key',
    'Client TLS key',
    'Path to client key for mTLS authorization',
  ),
  text('version', 'Version', "Version of the Kafka cluster e.g '2.2.0'"),
  text(
    'compression_codec',
    'Compression codec',
    'One of none, snappy, gzip, lz4 or zstd',
  ),
  number(
    'compression_level',
    'Compression level',
    'Compression level of the Kafka cluster',
  ),
  number(
    'batch_size',
    'Batch size',
    'Batch size of the events; used only when a queue directory is set',
  ),
  text(
    'batch_commit_timeout',
    'Batch commit timeout',
    'Commit timeout of the batch, e.g. 5s; used only when the batch size is above 1',
  ),
  ...COMMON,
];

const AMQP: readonly FieldDef[] = [
  text(
    'url',
    'URL',
    'AMQP server endpoint e.g. amqp://myuser:mypassword@localhost:5672',
    true,
  ),
  text('exchange', 'Exchange', 'Name of the AMQP exchange'),
  text('exchange_type', 'Exchange Type', 'AMQP exchange type'),
  text('routing_key', 'Routing Key', 'Routing key for publishing'),
  onOff(
    'mandatory',
    'Mandatory',
    "Quietly ignore undelivered messages when 'off', default is 'on'",
  ),
  onOff(
    'durable',
    'Durable',
    "Persist queue across broker restarts when set to 'on'",
  ),
  onOff('no_wait', 'No Wait', "Non-blocking message delivery when set to 'on'"),
  onOff(
    'internal',
    'Internal',
    "Exchange only used when bound to other exchanges when 'on'",
  ),
  onOff(
    'auto_deleted',
    'Auto Deleted',
    "Auto delete queue when 'on' and there are no consumers",
  ),
  onOff(
    'immediate',
    'Immediate',
    "Return messages that cannot be delivered to a consumer straight away when 'on', default is 'off'",
  ),
  onOff(
    'publisher_confirms',
    'Publisher confirms',
    "Enable consumer acknowledgement and publisher confirms, use this along with a queue directory for guaranteed delivery",
  ),
  number(
    'delivery_mode',
    'Delivery Mode',
    "'1' for non-persistent or '2' for persistent queue",
  ),
  ...COMMON,
];

const MQTT: readonly FieldDef[] = [
  text(
    'broker',
    'Broker',
    'MQTT server endpoint e.g. tcp://localhost:1883',
    true,
  ),
  text('topic', 'Topic', 'Name of the MQTT topic to publish', true),
  text('username', 'Username', 'MQTT username'),
  secret('password', 'Password', 'MQTT password'),
  number('qos', 'QoS', "Quality of service priority, defaults to '0'"),
  text(
    'keep_alive_interval',
    'Keep Alive Interval',
    'Keep-alive interval in s,m,h,d',
  ),
  text(
    'reconnect_interval',
    'Reconnect Interval',
    'Reconnect interval in s,m,h,d',
  ),
  ...COMMON,
];

const NATS: readonly FieldDef[] = [
  text('address', 'Address', "NATS server address e.g. '0.0.0.0:4222'", true),
  text('subject', 'Subject', 'NATS subscription subject', true),
  text('username', 'Username', 'NATS username'),
  secret('password', 'Password', 'NATS password'),
  secret('token', 'Token', 'NATS token'),
  ...TLS,
  text(
    'ping_interval',
    'Ping Interval',
    'Client ping commands interval in s,m,h,d',
  ),
  onOff(
    'tls_handshake_first',
    'TLS handshake first',
    "Set to 'on' to perform the TLS handshake before waiting for the server info",
  ),
  onOff('jetstream', 'JetStream', "Set to 'on' to publish to JetStream"),
  text(
    'user_credentials',
    'User credentials',
    'Path to the NATS user credentials (.creds) file for JWT authentication',
  ),
  secret('nkey_seed', 'NKey seed', 'NKey seed for NATS authentication'),
  text(
    'cert_authority',
    'Cert Authority',
    'Path to certificate chain of the target NATS server',
  ),
  text('client_cert', 'Client Cert', 'Client cert for NATS mTLS auth'),
  text(
    'client_key',
    'Client Key',
    'Client cert key for NATS mTLS authorization',
  ),
  ...COMMON,
];

const ELASTICSEARCH: readonly FieldDef[] = [
  {
    ...secret(
      'url',
      'URL',
      "Elasticsearch server's address, with optional authentication info",
    ),
    required: true,
  },
  text(
    'index',
    'Index',
    'Elasticsearch index to store/update events, index is auto-created',
    true,
  ),
  FORMAT,
  text('username', 'Username', 'Username for Elasticsearch basic-auth'),
  secret('password', 'Password', 'Password for Elasticsearch basic-auth'),
  ...COMMON,
];

const REDIS: readonly FieldDef[] = [
  text(
    'address',
    'Address',
    "Redis server's address e.g. localhost:6379",
    true,
  ),
  text(
    'key',
    'Key',
    'Redis key to store/update events, key is auto-created',
    true,
  ),
  text('user', 'User', 'Redis server user for the auth'),
  secret('password', 'Password', 'Redis server password'),
  ...COMMON,
];

const WEBHOOK: readonly FieldDef[] = [
  text(
    'endpoint',
    'Endpoint',
    'Webhook server endpoint e.g. http://localhost:8080/events',
    true,
  ),
  secret(
    'auth_token',
    'Auth Token',
    'Opaque string or JWT authorization token',
  ),
  text('client_cert', 'Client Cert', 'Client cert for Webhook mTLS auth'),
  text(
    'client_key',
    'Client Key',
    'Client cert key for Webhook mTLS authorization',
  ),
  ...COMMON,
];

const NSQ: readonly FieldDef[] = [
  text(
    'nsqd_address',
    'NSQD Address',
    "NSQ server address e.g. '127.0.0.1:4150'",
    true,
  ),
  text('topic', 'Topic', 'NSQ topic', true),
  ...TLS,
  ...COMMON,
];

/** Connection string key of the database targets whose string the connection builder fills. */
export const CONNECTION_KEY: Readonly<Record<string, string>> = {
  notify_postgres: 'connection_string',
  notify_mysql: 'dsn_string',
};

/** Fields shown per notification target (the connection string is handled by the page). */
export const TARGET_FIELDS: Readonly<Record<string, readonly FieldDef[]>> = {
  notify_postgres: DATABASE,
  notify_mysql: DATABASE,
  notify_elasticsearch: ELASTICSEARCH,
  notify_kafka: KAFKA,
  notify_amqp: AMQP,
  notify_mqtt: MQTT,
  notify_redis: REDIS,
  notify_nats: NATS,
  notify_nsq: NSQ,
  notify_webhook: WEBHOOK,
};
