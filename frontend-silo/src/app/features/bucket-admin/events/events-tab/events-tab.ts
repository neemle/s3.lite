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
