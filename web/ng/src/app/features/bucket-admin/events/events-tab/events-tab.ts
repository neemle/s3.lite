import {
  ChangeDetectionStrategy,
  Component,
  effect,
  inject,
  untracked,
} from '@angular/core';
import { MatButton, MatIconButton } from '@angular/material/button';
import { MatDialog } from '@angular/material/dialog';
import { MatIcon } from '@angular/material/icon';
import { MatTableModule } from '@angular/material/table';
import { MatTooltip } from '@angular/material/tooltip';
import { NotificationConfig } from '../../../../api/models/notification-config';
import { NotificationService } from '../../../../core/layout/notification.service';
import { ErrorBanner } from '../../../../shared/error-banner/error-banner';
import { LoadingState } from '../../../../shared/loading-state/loading-state';
import { bucketCan } from '../../common/bucket-access';
import { injectBucketName } from '../../common/bucket-route/bucket-route';
import { BUCKET_ACCESS } from '../../common/bucket-scopes';
import { confirmAction } from '../../../../shared/confirm-dialog/confirm-dialog-opener';
import { TabSection } from '../../common/tab-section/tab-section';
import {
  AddEventData,
  AddEventDialog,
} from '../add-event-dialog/add-event-dialog';
import { EventsStore, NewEvent } from '../events.store';

/** Bucket notification subscriptions: list, subscribe, delete. */
@Component({
  selector: 'app-bucket-events-tab',
  imports: [
    ErrorBanner,
    LoadingState,
    MatButton,
    MatIcon,
    MatIconButton,
    MatTableModule,
    MatTooltip,
    TabSection,
  ],
  providers: [EventsStore],
  templateUrl: './events-tab.html',
  styleUrl: './events-tab.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class EventsTab {
  protected readonly store = inject(EventsStore);
  private readonly dialog = inject(MatDialog);
  private readonly notify = inject(NotificationService);
  protected readonly bucket = injectBucketName();
  protected readonly canRead = bucketCan(this.bucket, BUCKET_ACCESS.readEvents);
  protected readonly canWrite = bucketCan(
    this.bucket,
    BUCKET_ACCESS.writeEvents,
  );
  protected readonly columns = ['arn', 'events', 'prefix', 'suffix', 'actions'];

  constructor() {
    effect(() => {
      const bucket = this.bucket();
      if (bucket && this.canRead()) {
        untracked(() => void this.store.load(bucket));
      }
    });
  }

  protected eventNames(event: NotificationConfig): string {
    return [...new Set(event.events ?? [])].join(', ') || 'other';
  }

  protected async subscribe(): Promise<void> {
    try {
      const arns = await this.store.arns();
      const save = (event: NewEvent) => this.store.add(this.bucket(), event);
      const data: AddEventData = { arns, save };
      this.dialog.open(AddEventDialog, { data, width: '560px' });
    } catch (failure) {
      this.notify.error(failure);
    }
  }

  protected async remove(event: NotificationConfig): Promise<void> {
    const confirmed = await confirmAction(this.dialog, {
      title: 'Delete Event',
      message: `Are you sure you want to delete the subscription ${event.arn}?`,
    });
    if (!confirmed) {
      return;
    }
    try {
      await this.store.remove(this.bucket(), event);
      this.notify.info('Event subscription deleted');
    } catch (failure) {
      this.notify.error(failure);
    }
  }
}
