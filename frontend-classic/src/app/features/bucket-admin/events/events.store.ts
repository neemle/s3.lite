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
import { NotificationConfig } from '../../../api/models/notification-config';
import { NotificationEventType } from '../../../api/models/notification-event-type';
import { BucketService } from '../../../api/services/bucket.service';
import { SystemService } from '../../../api/services/system.service';
import { listState } from '../../../shared/list-state';

export interface NewEvent {
  readonly arn: string;
  readonly events: readonly NotificationEventType[];
  readonly prefix: string;
  readonly suffix: string;
}

function unique<T>(values: readonly T[] | undefined): T[] {
  return [...new Set(values ?? [])];
}

/** Server state of the bucket notification subscriptions (one instance per events tab). */
@Injectable()
export class EventsStore {
  private readonly buckets = inject(BucketService);
  private readonly system = inject(SystemService);
  private readonly list = listState<NotificationConfig>();

  readonly events = this.list.items;
  readonly loading = this.list.loading;
  readonly error = this.list.error;

  load(bucket: string): Promise<void> {
    return this.list.load(async () => {
      const res = await this.buckets.listBucketEvents({ bucket_name: bucket });
      return res.events ?? [];
    });
  }

  async arns(): Promise<string[]> {
    const res = await this.system.arnList();
    return res.arns ?? [];
  }

  async add(bucket: string, event: NewEvent): Promise<void> {
    await this.buckets.createBucketEvent({
      bucket_name: bucket,
      body: {
        configuration: { ...event, events: unique(event.events) },
        ignoreExisting: true,
      },
    });
    await this.load(bucket);
  }

  async remove(bucket: string, event: NotificationConfig): Promise<void> {
    await this.buckets.deleteBucketEvent({
      bucket_name: bucket,
      arn: event.arn,
      body: {
        events: unique(event.events),
        prefix: event.prefix ?? '',
        suffix: event.suffix ?? '',
      },
    });
    await this.load(bucket);
  }
}
