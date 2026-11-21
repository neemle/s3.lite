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
import { Injectable, inject, signal } from '@angular/core';
import { ServiceService } from '../../api/services/service.service';
import { NotificationService } from './notification.service';

/** Tracks whether a configuration change requires a server restart (banner in the shell). */
@Injectable({ providedIn: 'root' })
export class ServerRestart {
  private readonly service = inject(ServiceService);
  private readonly notify = inject(NotificationService);
  private readonly neededState = signal(false);
  private readonly busyState = signal(false);

  readonly needed = this.neededState.asReadonly();
  readonly busy = this.busyState.asReadonly();

  markNeeded(): void {
    this.neededState.set(true);
  }

  async restart(): Promise<void> {
    this.busyState.set(true);
    try {
      await this.service.restartService();
      this.neededState.set(false);
    } catch (error) {
      this.notify.error(error);
    } finally {
      this.busyState.set(false);
    }
  }
}
