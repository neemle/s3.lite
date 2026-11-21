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
import { Injectable, computed, inject, signal } from '@angular/core';
import { Bucket } from '../../../api/models/bucket';
import { BucketAccess } from '../../../api/models/bucket-access';
import { BucketEncryptionInfo } from '../../../api/models/bucket-encryption-info';
import { BucketEncryptionRequest } from '../../../api/models/bucket-encryption-request';
import { BucketQuota } from '../../../api/models/bucket-quota';
import { BucketVersioningResponse } from '../../../api/models/bucket-versioning-response';
import { GetBucketRetentionConfigBody } from '../../../api/models/get-bucket-retention-config-body';
import { PutBucketRetentionRequest } from '../../../api/models/put-bucket-retention-request';
import { BucketService } from '../../../api/services/bucket.service';
import { toApiFailure } from '../../../core/http/api-failure';

export interface BucketSettings {
  readonly versioning: BucketVersioningResponse | null;
  readonly locking: boolean | null;
  readonly retention: GetBucketRetentionConfigBody | null;
  readonly encryption: BucketEncryptionInfo | null;
  readonly quota: BucketQuota | null;
}

const NO_SETTINGS: BucketSettings = {
  versioning: null,
  locking: null,
  retention: null,
  encryption: null,
  quota: null,
};

/** Optional settings may be forbidden or unset (404): they degrade to null instead of failing. */
async function optional<T>(request: Promise<T>): Promise<T | null> {
  try {
    return await request;
  } catch {
    return null;
  }
}

/** Server state of one bucket's details; provided by the details page, one instance per visit. */
@Injectable()
export class BucketDetailStore {
  private readonly api = inject(BucketService);
  private readonly nameState = signal('');
  private readonly infoState = signal<Bucket | null>(null);
  private readonly settingsState = signal<BucketSettings>(NO_SETTINGS);
  private readonly loadingState = signal(false);
  private readonly errorState = signal<string | null>(null);
  private generation = 0;

  readonly name = this.nameState.asReadonly();
  readonly info = this.infoState.asReadonly();
  readonly settings = this.settingsState.asReadonly();
  readonly loading = this.loadingState.asReadonly();
  readonly error = this.errorState.asReadonly();
  readonly lockingEnabled = computed(
    () => this.settingsState().locking === true,
  );

  /** Switches to a bucket and loads it. */
  async select(name: string): Promise<void> {
    this.nameState.set(name);
    this.infoState.set(null);
    this.settingsState.set(NO_SETTINGS);
    await this.reload();
  }

  async reload(): Promise<void> {
    const name = this.nameState();
    const run = ++this.generation;
    this.loadingState.set(true);
    this.errorState.set(null);
    try {
      const info = await this.api.bucketInfo({ name });
      const settings = await this.loadSettings(name);
      if (run === this.generation) {
        this.infoState.set(info);
        this.settingsState.set(settings);
      }
    } catch (error) {
      if (run === this.generation) {
        this.errorState.set(toApiFailure(error).message);
      }
    } finally {
      if (run === this.generation) {
        this.loadingState.set(false);
      }
    }
  }

  async setAccess(access: BucketAccess, definition?: string): Promise<void> {
    await this.api.bucketSetPolicy({
      name: this.nameState(),
      body: { access, definition },
    });
    await this.reload();
  }

  async setVersioning(enabled: boolean): Promise<void> {
    await this.api.setBucketVersioning({
      bucket_name: this.nameState(),
      body: { enabled },
    });
    await this.reload();
  }

  async setQuota(enabled: boolean, amount: number): Promise<void> {
    const body = { enabled, amount, quota_type: 'hard' as const };
    await this.api.setBucketQuota({ name: this.nameState(), body });
    await this.reload();
  }

  async setTags(tags: Record<string, string>): Promise<void> {
    await this.api.putBucketTags({
      bucket_name: this.nameState(),
      body: { tags },
    });
    await this.reload();
  }

  async setRetention(retention: PutBucketRetentionRequest): Promise<void> {
    await this.api.setBucketRetentionConfig({
      bucket_name: this.nameState(),
      body: retention,
    });
    await this.reload();
  }

  /** Turns the default encryption on with this setting, or off when there is none. */
  async setEncryption(request: BucketEncryptionRequest | null): Promise<void> {
    const bucket_name = this.nameState();
    await (request
      ? this.api.enableBucketEncryption({ bucket_name, body: request })
      : this.api.disableBucketEncryption({ bucket_name }));
    await this.reload();
  }

  async remove(): Promise<void> {
    await this.api.deleteBucket({ name: this.nameState() });
  }

  private async loadSettings(name: string): Promise<BucketSettings> {
    const params = { bucket_name: name };
    const [versioning, locking, retention, encryption, quota] =
      await Promise.all([
        optional(this.api.getBucketVersioning(params)),
        optional(this.api.getBucketObjectLockingStatus(params)),
        optional(this.api.getBucketRetentionConfig(params)),
        optional(this.api.getBucketEncryptionInfo(params)),
        optional(this.api.getBucketQuota({ name })),
      ]);
    return {
      versioning,
      locking: locking ? locking.object_locking_enabled === true : null,
      retention,
      encryption,
      quota,
    };
  }
}
