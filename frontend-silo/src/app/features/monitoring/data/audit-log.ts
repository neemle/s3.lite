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
/** One request-info record of `GET /logs/search` (React `IReqInfoSearchResults`). */
export interface AuditRecord {
  readonly id: string;
  readonly time: string;
  readonly api_name: string;
  readonly access_key: string;
  readonly bucket: string;
  readonly object: string;
  readonly remote_host: string;
  readonly request_id: string;
  readonly user_agent: string;
  readonly response_status: string;
  readonly response_status_code: string;
  readonly request_content_length: string;
  readonly response_content_length: string;
  readonly time_to_response_ns: string;
}

export type AuditColumn = keyof AuditRecord;

export const AUDIT_LABELS: Record<AuditColumn, string> = {
  id: 'ID',
  time: 'Timestamp',
  api_name: 'API Name',
  access_key: 'Access Key',
  bucket: 'Bucket',
  object: 'Object',
  remote_host: 'Remote Host',
  request_id: 'Request ID',
  user_agent: 'User Agent',
  response_status: 'Response Status',
  response_status_code: 'Response Status Code',
  request_content_length: 'Request Content Length',
  response_content_length: 'Response Content Length',
  time_to_response_ns: 'Time to Response (ns)',
};

export const DEFAULT_AUDIT_COLUMNS: readonly AuditColumn[] = [
  'time',
  'api_name',
  'access_key',
  'bucket',
  'object',
  'remote_host',
  'request_id',
  'user_agent',
  'response_status',
];

/** Filter inputs, each one a `fp=<key>:<value>` parameter of the search. */
export interface AuditFilters {
  readonly bucket: string;
  readonly api_name: string;
  readonly access_key: string;
  readonly user_agent: string;
  readonly object: string;
  readonly request_id: string;
  readonly response_status: string;
}

export const EMPTY_FILTERS: AuditFilters = {
  bucket: '',
  api_name: '',
  access_key: '',
  user_agent: '',
  object: '',
  request_id: '',
  response_status: '',
};

export type FilterKey = keyof AuditFilters;

export const FILTER_FIELDS: readonly { key: FilterKey; label: string }[] = [
  { key: 'bucket', label: 'Bucket' },
  { key: 'api_name', label: 'API Name' },
  { key: 'access_key', label: 'Access Key' },
  { key: 'user_agent', label: 'User Agent' },
  { key: 'object', label: 'Object' },
  { key: 'request_id', label: 'Request ID' },
  { key: 'response_status', label: 'Response Status' },
];

export function filterParams(filters: AuditFilters): string[] {
  return FILTER_FIELDS.filter(({ key }) => filters[key].trim() !== '').map(
    ({ key }) => `${key}:${filters[key].trim()}`,
  );
}

function field(source: Record<string, unknown>, key: string): string {
  const value = source[key];
  return typeof value === 'string' || typeof value === 'number'
    ? String(value)
    : '';
}

function toRecord(source: Record<string, unknown>): AuditRecord {
  return {
    id: field(source, 'id'),
    time: field(source, 'time'),
    api_name: field(source, 'api_name'),
    access_key: field(source, 'access_key'),
    bucket: field(source, 'bucket'),
    object: field(source, 'object'),
    remote_host: field(source, 'remote_host'),
    request_id: field(source, 'request_id'),
    user_agent: field(source, 'user_agent'),
    response_status: field(source, 'response_status'),
    response_status_code: field(source, 'response_status_code'),
    request_content_length: field(source, 'request_content_length'),
    response_content_length: field(source, 'response_content_length'),
    time_to_response_ns: field(source, 'time_to_response_ns'),
  };
}

/** The swagger types `results` as a bare object; the server sends an array of records. */
export function parseAuditResults(results: unknown): AuditRecord[] {
  if (!Array.isArray(results)) {
    return [];
  }
  return results
    .filter(
      (r): r is Record<string, unknown> => typeof r === 'object' && r !== null,
    )
    .map(toRecord);
}

export function formatAuditTime(time: string): string {
  const date = new Date(time);
  return Number.isNaN(date.getTime()) ? time || '-' : date.toLocaleString();
}

/** Value shown in a table cell. */
export function cellText(record: AuditRecord, column: AuditColumn): string {
  if (column === 'time') {
    return formatAuditTime(record.time);
  }
  return record[column] || '-';
}
