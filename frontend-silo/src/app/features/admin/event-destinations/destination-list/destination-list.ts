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
  computed,
  inject,
  signal,
} from '@angular/core';
import { FormsModule } from '@angular/forms';
import { MatButton, MatIconButton } from '@angular/material/button';
import { MatDialog } from '@angular/material/dialog';
import { MatFormField, MatLabel } from '@angular/material/form-field';
import { MatIcon } from '@angular/material/icon';
import { MatInput } from '@angular/material/input';
import { MatTableModule } from '@angular/material/table';
import { MatTooltip } from '@angular/material/tooltip';
import { RouterLink } from '@angular/router';
import { NotificationService } from '../../../../core/layout/notification.service';
import { PermissionService } from '../../../../core/permissions/permission.service';
import { ErrorBanner } from '../../../../shared/error-banner/error-banner';
import { LoadingState } from '../../../../shared/loading-state/loading-state';
import { PageHeader } from '../../../../shared/page-header/page-header';
import { confirmAction } from '../../../../shared/confirm-dialog/confirm-dialog-opener';
import { ADMIN_SCOPES } from '../../common/admin-scopes';
import {
  Destination,
  EventDestinationsStore,
} from '../event-destinations.store';

/** Configured notification targets: search, refresh, add, delete (reset). */
@Component({
  selector: 'app-event-destination-list',
  imports: [
    ErrorBanner,
    FormsModule,
    LoadingState,
    MatButton,
    MatFormField,
    MatIcon,
    MatIconButton,
    MatInput,
    MatLabel,
    MatTableModule,
    MatTooltip,
    PageHeader,
    RouterLink,
  ],
  providers: [EventDestinationsStore],
  templateUrl: './destination-list.html',
  styleUrl: './destination-list.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class DestinationList {
  protected readonly store = inject(EventDestinationsStore);
  private readonly dialog = inject(MatDialog);
  private readonly notify = inject(NotificationService);
  private readonly permissions = inject(PermissionService);

  protected readonly filter = signal('');
  protected readonly columns = ['status', 'service', 'actions'];
  protected readonly canWrite = computed(() =>
    this.permissions.can(ADMIN_SCOPES.configUpdate),
  );
  protected readonly visible = computed(() => {
    const term = this.filter().trim();
    return this.store
      .destinations()
      .filter((d) => d.serviceName.includes(term));
  });

  constructor() {
    void this.store.load();
  }

  protected async remove(destination: Destination): Promise<void> {
    const confirmed = await confirmAction(this.dialog, {
      title: 'Delete Endpoint',
      message:
        `Are you sure you want to delete the event destination ` +
        `${destination.serviceName} which is ${destination.status}?`,
    });
    if (!confirmed) {
      return;
    }
    try {
      await this.store.remove(destination);
      this.notify.info('Event destination deleted');
    } catch (failure) {
      this.notify.error(failure);
    }
  }
}
