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
