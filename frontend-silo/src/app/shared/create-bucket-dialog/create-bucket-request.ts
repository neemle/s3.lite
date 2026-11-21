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
import { MakeBucketRequest } from '../../api/models/make-bucket-request';
import { ObjectRetentionMode } from '../../api/models/object-retention-mode';
import { ObjectRetentionUnit } from '../../api/models/object-retention-unit';
import { SizeUnit, toBytes } from '../bucket-format';

/** Raw value of the create-bucket form. */
export interface CreateBucketForm {
  readonly name: string;
  readonly versioning: boolean;
  readonly locking: boolean;
  readonly quotaEnabled: boolean;
  readonly quotaAmount: number;
  readonly quotaUnit: SizeUnit;
  readonly retentionEnabled: boolean;
  readonly retentionMode: ObjectRetentionMode;
  readonly retentionUnit: ObjectRetentionUnit;
  readonly retentionValidity: number;
}

/** Maps the form to POST /buckets. Object locking implies versioning, retention needs locking. */
export function toMakeBucketRequest(form: CreateBucketForm): MakeBucketRequest {
  const request: MakeBucketRequest = { name: form.name };
  if (form.locking) {
    request.locking = true;
  }
  if (form.versioning || form.locking) {
    request.versioning = { enabled: true };
  }
  if (form.quotaEnabled) {
    request.quota = {
      enabled: true,
      amount: toBytes(form.quotaAmount, form.quotaUnit),
      quota_type: 'hard',
    };
  }
  if (form.locking && form.retentionEnabled) {
    request.retention = {
      mode: form.retentionMode,
      unit: form.retentionUnit,
      validity: form.retentionValidity,
    };
  }
  return request;
}
