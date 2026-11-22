// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { Injectable, inject } from '@angular/core';
import { TargetRecord } from './replication/target-records';
import { SignedHttp } from './signing/signed-http';

export interface BucketTagSet {
  TagSet?: { Tag?: { Key: string; Value: string } | { Key: string; Value: string }[] } | null;
}

/** What `/api/v1/account` tells about one bucket of the account. */
export interface AccountBucket {
  name: string;
  size?: number;
  objects?: number;
  created?: string;
  details?: {
    versioning?: boolean;
    versioningSuspended?: boolean;
    locking?: boolean;
    replication?: boolean;
    /** The tags as the server writes them: the tag set of S3 (one tag is an object, several are a list), `null` without tags. */
    tags?: BucketTagSet | null;
    quota?: { quota?: number };
  };
  access?: { read?: boolean; write?: boolean };
}

/** A statement of an IAM policy document, as far as the console reads it. */
export interface PolicyStatement {
  Effect?: string;
  Action?: string | string[];
  Resource?: string | string[];
}

export interface PolicyDocument {
  Statement?: PolicyStatement | PolicyStatement[];
}

/** The reply of `GET /api/v1/account`: the effective policy of the signed in user and the buckets the user sees. */
export interface AccountInfo {
  AccountName?: string;
  Policy?: PolicyDocument | null;
  Buckets?: AccountBucket[] | null;
}

/** What `/api/v1/info` tells that the console reads: the ARNs of the event targets and the state of each target. */
export interface ServerInfo {
  sqsARN?: string[];
  services?: {
    /** One entry per service, naming the targets of the service with their state. */
    notifications?: Record<string, Record<string, { status?: string }>[]>[];
  };
}

/** The admin REST API (`/api/v1`) of the server: JSON over signed calls. */
@Injectable({ providedIn: 'root' })
export class AdminApi {
  private readonly http = inject(SignedHttp);

  /** The account of the signed in user; the call also proves that the key pair is good. */
  account(): Promise<AccountInfo> {
    return this.http.json<AccountInfo>('GET', '/api/v1/account');
  }

  /** The state of the server. */
  info(): Promise<ServerInfo> {
    return this.http.json<ServerInfo>('GET', '/api/v1/info');
  }

  /** Restarts the server; it answers before it goes down. */
  async restart(): Promise<void> {
    await this.http.json('POST', '/api/v1/service/restart');
  }

  /** The hard quota of a bucket in bytes; 0 when there is none. */
  async bucketQuota(bucket: string): Promise<number> {
    const quota = await this.http.json<{ quota?: number }>('GET', `/api/v1/buckets/${encodeURIComponent(bucket)}/quota`);
    return quota.quota ?? 0;
  }

  /** Sets the hard quota of a bucket in bytes; 0 removes it. */
  async setBucketQuota(bucket: string, bytes: number): Promise<void> {
    await this.http.json('PUT', `/api/v1/buckets/${encodeURIComponent(bucket)}/quota`, { body: { quota: bytes, size: bytes, quotatype: 'hard' } });
  }

  /** The reply of a GET, or `null` when the server refuses or fails: for probes of what the user may see. */
  async probe<T = unknown>(path: string): Promise<T | null> {
    try {
      return (await this.http.json<T>('GET', path)) ?? null;
    } catch {
      return null;
    }
  }

  /** The remote replication targets of a bucket; a bucket without targets answers `null`. */
  async replicationTargets(bucket: string): Promise<TargetRecord[]> {
    return (await this.http.json<TargetRecord[] | null>('GET', `/api/v1/buckets/${encodeURIComponent(bucket)}/replication-targets`)) ?? [];
  }

  /** Makes a remote target for the bucket and answers its ARN (the ARN of an equal target that exists already). */
  async setReplicationTarget(bucket: string, target: TargetRecord): Promise<string> {
    const reply = await this.http.json<{ arn: string }>('PUT', `/api/v1/buckets/${encodeURIComponent(bucket)}/replication-targets`, { body: target });
    return reply.arn;
  }

  async removeReplicationTarget(bucket: string, arn: string): Promise<void> {
    await this.http.json('DELETE', `/api/v1/buckets/${encodeURIComponent(bucket)}/replication-targets`, { query: { arn } });
  }
}
