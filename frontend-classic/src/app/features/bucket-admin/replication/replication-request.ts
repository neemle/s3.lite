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
import { MultiBucketReplication } from '../../../api/models/multi-bucket-replication';

export const BANDWIDTH_UNITS = ['Mi', 'Gi', 'Ti', 'Pi', 'Ei'] as const;

export type BandwidthUnit = (typeof BANDWIDTH_UNITS)[number];

export type SyncMode = 'async' | 'sync';

/** Values of the "add replication rule" form. */
export interface ReplicationForm {
  readonly priority: number;
  readonly targetUrl: string;
  readonly useTls: boolean;
  readonly accessKey: string;
  readonly secretKey: string;
  readonly targetBucket: string;
  readonly region: string;
  readonly syncMode: SyncMode;
  readonly bandwidth: number;
  readonly bandwidthUnit: BandwidthUnit;
  readonly healthCheckPeriod: number;
  readonly storageClass: string;
  readonly prefix: string;
  readonly tags: string;
  readonly replicateDeleteMarkers: boolean;
  readonly replicateDeletes: boolean;
  readonly replicateMetadata: boolean;
  readonly replicateExistingObjects: boolean;
}

/** Bytes per second for a binary-prefixed amount (Mi = 1024^2 ... Ei = 1024^6). */
export function bandwidthBytes(amount: number, unit: BandwidthUnit): number {
  const power = BANDWIDTH_UNITS.indexOf(unit) + 2;
  return Math.round(amount * 1024 ** power);
}

/** Request body of SetMultiBucketReplication for one origin -> target bucket pair. */
export function toMultiBucketReplication(
  origin: string,
  form: ReplicationForm,
): MultiBucketReplication {
  const scheme = form.useTls ? 'https://' : 'http://';
  const isAsync = form.syncMode === 'async';
  return {
    accessKey: form.accessKey,
    secretKey: form.secretKey,
    targetURL: `${scheme}${form.targetUrl}`,
    region: form.region,
    bucketsRelation: [
      { originBucket: origin, destinationBucket: form.targetBucket },
    ],
    syncMode: form.syncMode,
    bandwidth: isAsync ? bandwidthBytes(form.bandwidth, form.bandwidthUnit) : 0,
    healthCheckPeriod: form.healthCheckPeriod,
    prefix: form.prefix,
    tags: form.tags,
    priority: form.priority,
    storageClass: form.storageClass,
    replicateDeleteMarkers: form.replicateDeleteMarkers,
    replicateDeletes: form.replicateDeletes,
    replicateMetadata: form.replicateMetadata,
    replicateExistingObjects: form.replicateExistingObjects,
  };
}

/** Strips the S3 ARN prefix from a replication destination for display. */
export function destinationName(arn: string | undefined): string {
  return (arn ?? '').replace('arn:aws:s3:::', '');
}
