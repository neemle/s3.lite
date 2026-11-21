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
  input,
  output,
} from '@angular/core';
import { MatButton, MatIconButton } from '@angular/material/button';
import { MatDialog } from '@angular/material/dialog';
import { MatIcon } from '@angular/material/icon';
import { MatTableModule } from '@angular/material/table';
import { MatTooltip } from '@angular/material/tooltip';
import { Configuration } from '../../../api/models/configuration';
import { NotificationService } from '../../../core/layout/notification.service';
import { confirmAction } from '../../../shared/confirm-dialog/confirm-dialog-opener';
import { SettingsApi } from '../data/settings-api';
import { SubsystemDef } from '../data/subsystems';
import { EndpointRow, toEndpointRow } from '../data/webhook-rows';
import {
  WebhookDialog,
  WebhookDialogData,
} from '../webhook-dialog/webhook-dialog';

/** Named webhook targets of a subsystem (logger or audit): list, add, edit, delete/reset. */
@Component({
  selector: 'app-settings-webhook-endpoints',
  imports: [MatButton, MatIcon, MatIconButton, MatTableModule, MatTooltip],
  templateUrl: './webhook-endpoints.html',
  styleUrl: './webhook-endpoints.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class WebhookEndpoints {
  readonly subsystem = input.required<SubsystemDef>();
  readonly configs = input.required<readonly Configuration[]>();
  readonly canWrite = input(false);
  /** Emitted after a successful change so the owner reloads the list. */
  readonly changed = output<void>();

  private readonly dialog = inject(MatDialog);
  private readonly api = inject(SettingsApi);
  private readonly notify = inject(NotificationService);
  protected readonly columns = ['status', 'name', 'endpoint', 'actions'];
  protected readonly rows = computed(() => this.configs().map(toEndpointRow));

  protected open(existing: Configuration | null): void {
    const { id, label } = this.subsystem();
    const data: WebhookDialogData = {
      type: id,
      label,
      existing,
      canWrite: this.canWrite(),
    };
    const ref = this.dialog.open(WebhookDialog, { data, width: '520px' });
    ref.afterClosed().subscribe((saved) => {
      if (saved === true) {
        this.changed.emit();
      }
    });
  }

  protected async remove(row: EndpointRow): Promise<void> {
    const confirmed = await confirmAction(this.dialog, {
      title: row.isDefault ? 'Reset Default Webhook' : 'Delete Webhook',
      message: this.removeMessage(row),
      confirmText: row.isDefault ? 'Reset' : 'Delete',
    });
    if (!confirmed) {
      return;
    }
    try {
      await this.api.reset(row.name);
      this.changed.emit();
    } catch (failure) {
      this.notify.error(failure);
    }
  }

  private removeMessage(row: EndpointRow): string {
    const verb = row.isDefault
      ? 'reset the Default'
      : 'delete the Configured Endpoint';
    return `Are you sure you want to ${verb} ${row.name}?`;
  }
}
