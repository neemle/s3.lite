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
import { BucketObject } from '../../api/models/bucket-object';
import { GetBucketRetentionConfigBody } from '../../api/models/get-bucket-retention-config-body';

/** Which object (and optionally which version) the panel shows; read from the route. */
export interface ObjectRef {
  readonly bucket: string;
  readonly key: string;
  readonly versionId: string;
}

/** Bucket facts that decide which object actions are offered. */
export interface BucketContext {
  readonly versioned: boolean;
  readonly lockingEnabled: boolean;
  readonly retention: GetBucketRetentionConfigBody | null;
}

export type PreviewKind = 'image' | 'pdf' | 'audio' | 'video' | 'text' | 'none';

export type ObjectMetadata = Readonly<Record<string, unknown>>;

export type LoadStatus = 'idle' | 'loading' | 'ready' | 'error';

/** Everything a dialog needs to act on one version of an object. */
export interface ObjectTarget {
  readonly bucket: string;
  readonly object: BucketObject;
}

export const EMPTY_REF: ObjectRef = { bucket: '', key: '', versionId: '' };

export const EMPTY_CONTEXT: BucketContext = {
  versioned: false,
  lockingEnabled: false,
  retention: null,
};
