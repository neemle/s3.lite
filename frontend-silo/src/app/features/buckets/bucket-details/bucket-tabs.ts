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
import { BUCKET_SCOPES, BucketPermissions } from '../bucket-permissions';

export interface BucketTab {
  readonly path: string;
  readonly label: string;
  readonly disabled: boolean;
}

/** Tabs of the bucket details page; a tab the user cannot use stays visible but disabled. */
export function bucketTabs(
  permissions: BucketPermissions,
  bucket: string,
  distributed: boolean,
): BucketTab[] {
  const allows = (scopes: readonly string[]) =>
    permissions.allows(bucket, scopes);
  return [
    { path: 'summary', label: 'Summary', disabled: false },
    {
      path: 'objects',
      label: 'Objects',
      disabled: !permissions.canBrowse(bucket),
    },
    {
      path: 'events',
      label: 'Events',
      disabled: !allows(BUCKET_SCOPES.events),
    },
    {
      path: 'replication',
      label: 'Replication',
      disabled: !distributed || !allows(BUCKET_SCOPES.replication),
    },
    {
      path: 'lifecycle',
      label: 'Lifecycle',
      disabled: !allows(BUCKET_SCOPES.lifecycle),
    },
    {
      path: 'access',
      label: 'Access',
      disabled: !allows(BUCKET_SCOPES.access),
    },
  ];
}
