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
  inject,
  output,
  signal,
} from '@angular/core';
import { MatButton } from '@angular/material/button';
import { MatIcon } from '@angular/material/icon';
import { MatTooltip } from '@angular/material/tooltip';
import { NotificationService } from '../../../core/layout/notification.service';
import { ConfigTransferService } from '../data/config-transfer.service';
import { injectCanConfigure } from '../data/settings-access';

/** Export / Import buttons of the whole server configuration. */
@Component({
  selector: 'app-settings-config-transfer',
  imports: [MatButton, MatIcon, MatTooltip],
  templateUrl: './config-transfer.html',
  styleUrl: './config-transfer.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class ConfigTransfer {
  /** Emitted after a successful import so the open section reloads. */
  readonly imported = output<void>();

  private readonly transfer = inject(ConfigTransferService);
  private readonly notify = inject(NotificationService);
  protected readonly canConfigure = injectCanConfigure();
  protected readonly busy = signal(false);

  protected async export(): Promise<void> {
    await this.run(() => this.transfer.exportToFile());
  }

  protected async import(input: HTMLInputElement): Promise<void> {
    const file = input.files?.item(0);
    input.value = '';
    if (!file) {
      return;
    }
    const done = await this.run(() => this.transfer.importFile(file));
    if (done) {
      this.notify.info(
        'Configuration imported. Restart the server to apply it.',
      );
      this.imported.emit();
    }
  }

  private async run(action: () => Promise<void>): Promise<boolean> {
    this.busy.set(true);
    try {
      await action();
      return true;
    } catch (failure) {
      this.notify.error(failure);
      return false;
    } finally {
      this.busy.set(false);
    }
  }
}
