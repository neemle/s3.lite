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
/** UI scopes (held on the `console-ui` resource) that gate the admin screens. */
export const ADMIN_SCOPES = {
  serverInfo: 'admin:ServerInfo',
  configUpdate: 'admin:ConfigUpdate',
  kmsAll: 'kms:*',
  kmsStatus: 'kms:Status',
  kmsMetrics: 'kms:Metrics',
  kmsApis: 'kms:API',
  kmsVersion: 'kms:Version',
  kmsCreateKey: 'kms:CreateKey',
  kmsListKeys: 'kms:ListKeys',
  kmsImportKey: 'kms:ImportKey',
} as const;

/** Scopes of which at least one opens the KMS pages (`kms:*` is not expanded by the grants). */
export function kmsScopes(...actions: string[]): string[] {
  return [ADMIN_SCOPES.kmsAll, ...actions];
}
