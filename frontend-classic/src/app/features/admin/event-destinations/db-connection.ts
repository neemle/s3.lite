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
/** Discrete parts of a database connection, composed into the target's connection string. */
export interface DbConnection {
  readonly host: string;
  readonly port: string;
  readonly database: string;
  readonly user: string;
  readonly password: string;
  /** Postgres only; empty leaves the server default. */
  readonly sslMode: string;
}

export const EMPTY_CONNECTION: DbConnection = {
  host: '',
  port: '',
  database: '',
  user: '',
  password: '',
  sslMode: '',
};

/** `host=h dbname=d user=u password=p port=5432 sslmode=require`, empty parts left out. */
export function postgresConnectionString(c: DbConnection): string {
  const parts: [string, string][] = [
    ['host', c.host],
    ['dbname', c.database],
    ['user', c.user],
    ['password', c.password],
    ['port', c.port],
    ['sslmode', c.sslMode],
  ];
  return parts
    .filter(([, value]) => value !== '')
    .map(([key, value]) => `${key}=${value}`)
    .join(' ');
}

/** `user:password@tcp(host:port)/database`. */
export function mysqlDsn(c: DbConnection): string {
  const parts = [c.host, c.port, c.database, c.user, c.password];
  if (parts.every((part) => part === '')) {
    return '';
  }
  return `${c.user}:${c.password}@tcp(${c.host}:${c.port})/${c.database}`;
}

export function composeConnection(configKey: string, c: DbConnection): string {
  return configKey === 'notify_mysql'
    ? mysqlDsn(c)
    : postgresConnectionString(c);
}
