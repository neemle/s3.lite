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
import { Injectable, inject } from '@angular/core';
import { DOWNLOAD_LINK_SECONDS, S3ObjectApi } from '../../../adapter/signing/s3-object-api';
import { ObjectRetentionMode } from '../../../api/models/object-retention-mode';
import { BucketService } from '../../../api/services/bucket.service';
import { ObjectService } from '../../../api/services/object.service';
import { NotificationService } from '../../../core/layout/notification.service';
import { baseName } from '../logic/format';
import { ObjectRef } from '../object-details.types';

export interface DeleteOptions {
  readonly allVersions: boolean;
  readonly bypassGovernance: boolean;
}

/** Version param the object endpoints require; unversioned objects send an empty string. */
function version(ref: ObjectRef): string {
  return ref.versionId;
}

/**
 * Write operations on one object. Failures are shown as a toast and reported as `false`
 * (or `undefined` for value-returning calls), so dialogs only branch on the outcome.
 */
@Injectable({ providedIn: 'root' })
export class ObjectMutations {
  private readonly objects = inject(ObjectService);
  private readonly buckets = inject(BucketService);
  private readonly notify = inject(NotificationService);
  private readonly s3 = inject(S3ObjectApi);

  setTags(ref: ObjectRef, tags: Record<string, string>): Promise<boolean> {
    const params = {
      bucket_name: ref.bucket,
      prefix: ref.key,
      version_id: version(ref),
      body: { tags },
    };
    return this.attempt(() => this.objects.putObjectTags(params));
  }

  setLegalHold(ref: ObjectRef, enabled: boolean): Promise<boolean> {
    const status = enabled ? 'enabled' : 'disabled';
    const params = {
      bucket_name: ref.bucket,
      prefix: ref.key,
      version_id: version(ref),
      body: { status },
    } as const;
    return this.attempt(() => this.objects.putObjectLegalHold(params));
  }

  setRetention(
    ref: ObjectRef,
    mode: ObjectRetentionMode,
    expires: string,
  ): Promise<boolean> {
    const body = { mode, expires };
    const params = {
      bucket_name: ref.bucket,
      prefix: ref.key,
      version_id: version(ref),
      body,
    };
    return this.attempt(() => this.objects.putObjectRetention(params));
  }

  clearRetention(ref: ObjectRef): Promise<boolean> {
    const params = {
      bucket_name: ref.bucket,
      prefix: ref.key,
      version_id: version(ref),
    };
    return this.attempt(() => this.objects.deleteObjectRetention(params));
  }

  restoreVersion(ref: ObjectRef): Promise<boolean> {
    const params = {
      bucket_name: ref.bucket,
      prefix: ref.key,
      version_id: version(ref),
    };
    return this.attempt(() => this.objects.putObjectRestore(params));
  }

  /** A specific version is deleted by id; otherwise the object (optionally with every version). */
  deleteObject(ref: ObjectRef, options: DeleteOptions): Promise<boolean> {
    const base = {
      bucket_name: ref.bucket,
      prefix: ref.key,
      bypass: options.bypassGovernance,
    };
    const params = ref.versionId
      ? { ...base, version_id: ref.versionId }
      : {
          ...base,
          recursive: ref.key.endsWith('/'),
          all_versions: options.allVersions,
        };
    return this.attempt(() => this.objects.deleteObject(params));
  }

  /** Presigned URL valid for `seconds`; undefined when the call failed. */
  async share(ref: ObjectRef, seconds: number): Promise<string | undefined> {
    const params = {
      bucket_name: ref.bucket,
      prefix: ref.key,
      version_id: ref.versionId || 'null',
      expires: `${seconds}s`,
    };
    return this.value(() => this.objects.shareObject(params));
  }

  /** Longest share link validity the server allows, in seconds. */
  async maxShareSeconds(): Promise<number | undefined> {
    const response = await this.value(() => this.buckets.getMaxShareLinkExp());
    return response?.exp;
  }

  /** Object content for the preview dialog (served inline). */
  fetchContent(ref: ObjectRef): Promise<Blob | undefined> {
    const params = {
      bucket_name: ref.bucket,
      prefix: ref.key,
      version_id: ref.versionId || undefined,
      preview: true,
    };
    return this.value(() => this.objects.downloadObject(params));
  }

  /** A signed link that makes the browser save the version, so large objects stream to disk instead of into memory. */
  async downloadUrl(ref: ObjectRef): Promise<string | undefined> {
    return this.value(() =>
      this.s3.link(ref.bucket, ref.key, {
        seconds: DOWNLOAD_LINK_SECONDS,
        versionId: ref.versionId || undefined,
        saveAs: baseName(ref.key),
      }),
    );
  }

  private async attempt(call: () => Promise<unknown>): Promise<boolean> {
    try {
      await call();
      return true;
    } catch (error) {
      this.notify.error(error);
      return false;
    }
  }

  private async value<T>(call: () => Promise<T>): Promise<T | undefined> {
    try {
      return await call();
    } catch (error) {
      this.notify.error(error);
      return undefined;
    }
  }
}
