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
import { BucketObject } from '../../../api/models/bucket-object';
import { BucketService } from '../../../api/services/bucket.service';
import { ObjectService } from '../../../api/services/object.service';
import { toApiFailure } from '../../../core/http/api-failure';
import { baseName } from '../logic/format';
import {
  BucketContext,
  EMPTY_CONTEXT,
  EMPTY_REF,
  LoadStatus,
  ObjectMetadata,
  ObjectRef,
} from '../object-details.types';

function byNewest(a: BucketObject, b: BucketObject): number {
  return (
    new Date(b.last_modified ?? 0).getTime() -
    new Date(a.last_modified ?? 0).getTime()
  );
}

function settled<T>(result: PromiseSettledResult<T>): T | null {
  return result.status === 'fulfilled' ? result.value : null;
}

/**
 * Server state of the object details panel: the versions of one key, the metadata of the shown
 * version and the bucket facts (versioning, locking, default retention). Provide it per panel.
 * Which dialog is open and similar view state stays in the components.
 */
@Injectable()
export class ObjectDetailsStore {
  private readonly objects = inject(ObjectService);
  private readonly buckets = inject(BucketService);
  private generation = 0;

  private readonly refState = signal<ObjectRef>(EMPTY_REF);
  private readonly versionsState = signal<readonly BucketObject[]>([]);
  private readonly metadataState = signal<ObjectMetadata>({});
  private readonly contextState = signal<BucketContext>(EMPTY_CONTEXT);
  private readonly statusState = signal<LoadStatus>('idle');
  private readonly errorState = signal('');
  private readonly metadataLoadingState = signal(false);

  readonly ref = this.refState.asReadonly();
  readonly versions = this.versionsState.asReadonly();
  readonly metadata = this.metadataState.asReadonly();
  readonly context = this.contextState.asReadonly();
  readonly status = this.statusState.asReadonly();
  readonly error = this.errorState.asReadonly();
  readonly metadataLoading = this.metadataLoadingState.asReadonly();

  /** The latest version of the key (what a plain click on the object shows). */
  readonly latest = computed(() => {
    const list = this.versionsState();
    return list.find((item) => item.is_latest) ?? list[0] ?? null;
  });

  /** The version being shown: the one in the route, else the latest. */
  readonly selected = computed(() => {
    const id = this.refState().versionId;
    const match = id
      ? this.versionsState().find((item) => item.version_id === id)
      : null;
    return match ?? this.latest();
  });

  readonly displayName = computed(() => baseName(this.refState().key));
  readonly totalSize = computed(() =>
    this.versionsState().reduce((sum, item) => sum + (item.size ?? 0), 0),
  );

  /** Apply a new route target: a different key reloads everything, a version switch only metadata. */
  apply(ref: ObjectRef): void {
    const previous = this.refState();
    this.refState.set(ref);
    if (!ref.key || !ref.bucket) {
      this.reset();
    } else if (previous.bucket !== ref.bucket || previous.key !== ref.key) {
      void this.reload();
    } else if (previous.versionId !== ref.versionId) {
      void this.loadMetadata(this.generation);
    }
  }

  /** Fetch versions, bucket context and metadata again (after a write). */
  async reload(): Promise<void> {
    const run = ++this.generation;
    const ref = this.refState();
    if (this.versionsState().length === 0) {
      this.statusState.set('loading');
    }
    this.errorState.set('');
    try {
      const [versions, context] = await Promise.all([
        this.fetchVersions(ref),
        this.fetchContext(ref.bucket),
      ]);
      if (run !== this.generation) {
        return;
      }
      this.versionsState.set(versions);
      this.contextState.set(context);
      this.statusState.set('ready');
      await this.loadMetadata(run);
    } catch (error) {
      if (run === this.generation) {
        this.errorState.set(this.describe(error));
        this.statusState.set('error');
      }
    }
  }

  private reset(): void {
    this.generation += 1;
    this.versionsState.set([]);
    this.metadataState.set({});
    this.statusState.set('idle');
  }

  private async fetchVersions(ref: ObjectRef): Promise<BucketObject[]> {
    const response = await this.objects.listObjects({
      bucket_name: ref.bucket,
      prefix: ref.key,
      with_versions: true,
      with_metadata: true,
    });
    return (response.objects ?? [])
      .filter((item) => item.name === ref.key)
      .sort(byNewest);
  }

  private async fetchContext(bucket: string): Promise<BucketContext> {
    const params = { bucket_name: bucket };
    const [versioning, locking, retention] = await Promise.allSettled([
      this.buckets.getBucketVersioning(params),
      this.buckets.getBucketObjectLockingStatus(params),
      this.buckets.getBucketRetentionConfig(params),
    ]);
    return {
      versioned: ['enabled', 'suspended'].includes(
        (settled(versioning)?.status ?? '').toLowerCase(),
      ),
      lockingEnabled: settled(locking)?.object_locking_enabled ?? false,
      retention: settled(retention),
    };
  }

  private async loadMetadata(run: number): Promise<void> {
    const shown = this.selected();
    if (!shown || shown.is_delete_marker) {
      this.metadataState.set({});
      return;
    }
    this.metadataLoadingState.set(true);
    const metadata = await this.fetchMetadata(shown);
    if (run === this.generation && this.selected() === shown) {
      this.metadataState.set(metadata);
    }
    this.metadataLoadingState.set(false);
  }

  private async fetchMetadata(shown: BucketObject): Promise<ObjectMetadata> {
    const ref = this.refState();
    try {
      const response = await this.objects.getObjectMetadata({
        bucket_name: ref.bucket,
        prefix: ref.key,
        versionID: shown.version_id ?? '',
      });
      return response.objectMetadata ?? {};
    } catch {
      return {};
    }
  }

  private describe(error: unknown): string {
    const failure = toApiFailure(error);
    return failure.detail
      ? `${failure.message}: ${failure.detail}`
      : failure.message;
  }
}
