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
/** Resource key under which the server lists UI-level (console) grants. */
export const CONSOLE_UI_RESOURCE = 'console-ui';
export const S3_ALL_RESOURCES = 'arn:aws:s3:::*';

export const SCOPES = {
  s3All: 's3:*',
  adminAll: 'admin:*',
  kmsAll: 'kms:*',
  s3ListBucket: 's3:ListBucket',
  s3ListAll: 's3:List*',
  s3PutObject: 's3:PutObject',
  s3PutAll: 's3:Put*',
  s3DeleteObject: 's3:DeleteObject',
  s3CreateBucket: 's3:CreateBucket',
  adminListUsers: 'admin:ListUsers',
  adminListGroups: 'admin:ListGroups',
  adminListUserPolicies: 'admin:ListUserPolicies',
  adminServerInfo: 'admin:ServerInfo',
  adminConfigUpdate: 'admin:ConfigUpdate',
  adminConsoleLog: 'admin:ConsoleLog',
  adminHealthInfo: 'admin:OBDInfo',
  adminCreateServiceAccount: 'admin:CreateServiceAccount',
} as const;
