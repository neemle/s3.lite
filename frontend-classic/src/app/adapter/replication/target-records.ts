// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.

/** A remote target of a bucket as the admin API writes and reads it (`/api/v1/buckets/{bucket}/replication-targets`). */
export interface TargetRecord {
  sourcebucket?: string;
  /** Host and port of the remote server, without a scheme. */
  endpoint: string;
  credentials?: { accessKey: string; secretKey?: string };
  targetbucket: string;
  secure: boolean;
  type: 'replication';
  region?: string;
  /** Bytes per second; 0 or absent is no limit. */
  bandwidthlimit?: number;
  replicationSync?: boolean;
  /** Nanoseconds (a Go duration). */
  healthCheckDuration?: number;
  arn?: string;
  isOnline?: boolean;
}
