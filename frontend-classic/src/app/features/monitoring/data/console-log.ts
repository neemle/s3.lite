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
/** One entry of the `/ws/console` stream (shape of the s3.lite console log message). */
export interface ConsoleLog {
  readonly id: number;
  readonly time: string;
  readonly errKind: string;
  readonly level: string;
  readonly node: string;
  readonly consoleMsg: string;
  readonly userAgent: string;
  readonly requestID: string;
  readonly remoteHost: string;
  readonly deploymentId: string;
  readonly apiName: string;
  readonly errorMessage: string;
  readonly backtrace: readonly string[];
}

export interface LogDetail {
  readonly label: string;
  readonly value: string;
}

/** The server sends this all-empty record as a keep-alive. */
const EMPTY_TIME = '00:00:00 UTC 01/01/0001';
const ANSI = /\x1B?\[[0-9;]+m/g;
const BOX_DRAWING = /[━┏┓┃┗┛]/g;
const TIME_FORMAT = /^(\d{2}):(\d{2}):(\d{2}) \S+ (\d{2})\/(\d{2})\/(\d{4})$/;

let lastId = 0;

function text(source: Record<string, unknown>, key: string): string {
  const value = source[key];
  return typeof value === 'string' || typeof value === 'number'
    ? String(value)
    : '';
}

function record(
  source: Record<string, unknown>,
  key: string,
): Record<string, unknown> {
  const value = source[key];
  return typeof value === 'object' && value !== null
    ? (value as Record<string, unknown>)
    : {};
}

function strings(value: unknown): string[] {
  return Array.isArray(value)
    ? value.filter((v): v is string => typeof v === 'string')
    : [];
}

function isKeepAlive(entry: ConsoleLog): boolean {
  return (
    entry.time === EMPTY_TIME &&
    entry.level === '' &&
    entry.errKind === '' &&
    entry.consoleMsg === '' &&
    entry.node === ''
  );
}

function build(source: Record<string, unknown>): ConsoleLog {
  const error = record(source, 'error');
  return {
    id: ++lastId,
    time: text(source, 'time'),
    errKind: text(source, 'errKind'),
    level: text(source, 'level'),
    node: text(source, 'node'),
    consoleMsg: text(source, 'ConsoleMsg'),
    userAgent: text(source, 'userAgent'),
    requestID: text(source, 'requestID'),
    remoteHost: text(source, 'remotehost'),
    deploymentId: text(source, 'deploymentid'),
    apiName: text(record(source, 'api'), 'name'),
    errorMessage: text(error, 'message'),
    backtrace: strings(error['source']),
  };
}

/** Parses one websocket frame; keep-alives and malformed frames give null. */
export function parseConsoleLog(frame: unknown): ConsoleLog | null {
  try {
    const parsed: unknown = JSON.parse(String(frame));
    if (typeof parsed !== 'object' || parsed === null) {
      return null;
    }
    const entry = build(parsed as Record<string, unknown>);
    return isKeepAlive(entry) ? null : entry;
  } catch {
    return null;
  }
}

/** Epoch seconds of "HH:mm:ss UTC MM/dd/yyyy", or null for unset times. */
export function logEpoch(time: string): number | null {
  const m = TIME_FORMAT.exec(time);
  if (!m || Number(m[6]) < 1970) {
    return null;
  }
  const [h, min, s, month, day, year] = m.slice(1).map(Number);
  return Date.UTC(year, month - 1, day, h, min, s) / 1000;
}

export function stripAnsi(message: string): string {
  return message.replace(ANSI, '').replace(/\x1B/g, ' ');
}

/** Single-line summary of a log entry. */
export function logTitle(log: ConsoleLog): string {
  const message = log.consoleMsg || log.errorMessage;
  return stripAnsi(message)
    .replace(BOX_DRAWING, '')
    .replace(/\s+/g, ' ')
    .trim();
}

/** Label/value rows of the expanded view of an error entry. */
export function logDetails(log: ConsoleLog): LogDetail[] {
  const rows: LogDetail[] = [
    { label: 'API', value: log.apiName },
    { label: 'Time', value: log.time },
    { label: 'Node', value: log.node },
    { label: 'DeploymentID', value: log.deploymentId },
    { label: 'RequestID', value: log.requestID },
    { label: 'RemoteHost', value: log.remoteHost },
    { label: 'UserAgent', value: log.userAgent },
    { label: 'Error', value: log.errorMessage },
  ];
  return rows.filter((row) => row.value !== '');
}

export function logMatches(log: ConsoleLog, needle: string): boolean {
  if (needle === '') {
    return true;
  }
  const haystack = [
    log.consoleMsg,
    log.errorMessage,
    log.apiName,
    ...log.backtrace,
  ];
  return haystack.some((part) => part.toLowerCase().includes(needle));
}

/** Text filter plus optional user agent filter (React `ErrorLogs` filter rules). */
export function filterLogs(
  logs: readonly ConsoleLog[],
  filter: string,
  userAgent: string,
): ConsoleLog[] {
  const needle = filter.trim().toLowerCase();
  return logs.filter(
    (log) =>
      (userAgent === '' || log.userAgent === userAgent) &&
      logMatches(log, needle),
  );
}
