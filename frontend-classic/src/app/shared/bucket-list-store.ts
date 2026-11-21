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
import { Bucket } from '../api/models/bucket';
import { MakeBucketRequest } from '../api/models/make-bucket-request';
import { BucketService } from '../api/services/bucket.service';
import { toApiFailure } from '../core/http/api-failure';

/** Server state of the bucket list (GET /buckets and its mutations). */
@Injectable({ providedIn: 'root' })
export class BucketListStore {
  private readonly api = inject(BucketService);
  private readonly bucketsState = signal<readonly Bucket[]>([]);
  private readonly loadingState = signal(false);
  private readonly errorState = signal<string | null>(null);

  readonly buckets = this.bucketsState.asReadonly();
  readonly loading = this.loadingState.asReadonly();
  readonly error = this.errorState.asReadonly();
  readonly names = computed(() => this.bucketsState().map((b) => b.name));

  async load(): Promise<void> {
    this.loadingState.set(true);
    this.errorState.set(null);
    try {
      const response = await this.api.listBuckets();
      this.bucketsState.set(response.buckets ?? []);
    } catch (error) {
      this.errorState.set(toApiFailure(error).message);
    } finally {
      this.loadingState.set(false);
    }
  }

  /** Creates the bucket and refreshes the list; rejects with the ApiFailure. */
  async create(body: MakeBucketRequest): Promise<void> {
    await this.api.makeBucket({ body });
    await this.load();
  }

  /** Deletes the bucket and drops it from the list; rejects with the ApiFailure. */
  async remove(name: string): Promise<void> {
    await this.api.deleteBucket({ name });
    this.bucketsState.update((list) => list.filter((b) => b.name !== name));
  }
}
