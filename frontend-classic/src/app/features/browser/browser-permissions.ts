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
import { inject } from '@angular/core';
import { CanMatchFn } from '@angular/router';
import { PermissionService } from '../../core/permissions/permission.service';
import { SCOPES } from '../../core/permissions/scopes';

/** Scopes of which one lets the user see the bucket list (the React console `S3_LIST_BUCKET` pair). */
export const LIST_BUCKET_SCOPES = [SCOPES.s3ListBucket, SCOPES.s3ListAll];

/** Create-bucket is checked against any resource, as the bucket does not exist yet. */
export const CREATE_BUCKET_SCOPES = [SCOPES.s3CreateBucket];

export const canCreateBucket: CanMatchFn = () =>
  inject(PermissionService).has('*', CREATE_BUCKET_SCOPES);
