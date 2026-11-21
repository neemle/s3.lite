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
/** A permission requirement: any one of the scopes, or all of them with `matchAll`. */
export interface ScopeSpec {
  readonly scopes: readonly string[];
  readonly matchAll: boolean;
}

function anyOf(...scopes: string[]): ScopeSpec {
  return { scopes, matchAll: false };
}

function allOf(...scopes: string[]): ScopeSpec {
  return { scopes, matchAll: true };
}

/** Requirements per action, mirroring the React `SecureComponent` scopes (IAM_SCOPES). */
export const BUCKET_ACCESS = {
  readEvents: anyOf('s3:GetBucketNotification', 's3:Get*'),
  writeEvents: allOf('s3:PutBucketNotification', 's3:Put*', 'admin:ServerInfo'),
  readReplication: anyOf('s3:GetReplicationConfiguration', 's3:Get*'),
  writeReplication: allOf('s3:PutReplicationConfiguration', 's3:Put*'),
  readRules: anyOf('s3:GetBucketPolicy', 's3:Get*'),
  addRule: allOf(
    's3:GetBucketPolicy',
    's3:PutBucketPolicy',
    's3:Get*',
    's3:Put*',
  ),
  editRule: anyOf('s3:PutBucketPolicy', 's3:Put*'),
  deleteRule: anyOf('s3:DeleteBucketPolicy'),
  listPolicies: anyOf('admin:ListUserPolicies'),
  listUsers: allOf('admin:GetPolicy', 'admin:ListUsers', 'admin:ListGroups'),
  openPolicy: allOf('admin:GetPolicy', 'admin:ListUsers', 'admin:ListGroups'),
  openUser: anyOf('admin:GetUser'),
} as const;
