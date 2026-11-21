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
  DestroyRef,
  Injectable,
  computed,
  inject,
  signal,
} from '@angular/core';
import { Subscription, bufferTime, filter } from 'rxjs';
import { SystemService } from '../../../api/services/system.service';
import { toApiFailure } from '../../../core/http/api-failure';
import { ConsoleLog, filterLogs } from './console-log';
import { ConsoleLogSocket } from './console-log-socket';

export const MAX_BUFFERED_LOGS = 2000;
const BATCH_MS = 250;

/** State of the live log viewer; provided by the logs page so it dies with the page. */
@Injectable()
export class ConsoleLogStore {
  private readonly socket = inject(ConsoleLogSocket);
  private readonly system = inject(SystemService);
  private subscription: Subscription | null = null;

  private readonly logsState = signal<readonly ConsoleLog[]>([]);
  private readonly startedState = signal(false);
  private readonly nodesState = signal<readonly string[]>([]);
  private readonly errorState = signal<string | null>(null);

  readonly logs = this.logsState.asReadonly();
  readonly started = this.startedState.asReadonly();
  readonly nodes = this.nodesState.asReadonly();
  readonly error = this.errorState.asReadonly();
  readonly connection = this.socket.status;
  readonly filterText = signal('');
  readonly userAgent = signal('');

  readonly userAgents = computed(() => [
    ...new Set(
      this.logsState()
        .map((l) => l.userAgent)
        .filter(Boolean),
    ),
  ]);
  readonly visible = computed(() =>
    filterLogs(this.logsState(), this.filterText(), this.userAgent()),
  );

  constructor() {
    inject(DestroyRef).onDestroy(() => this.stop());
  }

  async loadNodes(): Promise<void> {
    try {
      this.nodesState.set(await this.system.listNodes());
    } catch (error) {
      this.errorState.set(toApiFailure(error).message);
    }
  }

  /** Clears the buffer and opens the stream (GET /ws/console). */
  start(logType: string, node: string): void {
    this.stop();
    this.logsState.set([]);
    this.errorState.set(null);
    this.startedState.set(true);
    this.subscription = this.socket
      .stream(logType, node)
      .pipe(
        bufferTime(BATCH_MS),
        filter((batch) => batch.length > 0),
      )
      .subscribe((batch) => this.append(batch));
  }

  stop(): void {
    this.subscription?.unsubscribe();
    this.subscription = null;
    this.startedState.set(false);
  }

  clear(): void {
    this.logsState.set([]);
  }

  /** Newest entries first, capped so a chatty server cannot exhaust memory. */
  private append(batch: readonly ConsoleLog[]): void {
    const newestFirst = [...batch].reverse();
    this.logsState.update((logs) =>
      [...newestFirst, ...logs].slice(0, MAX_BUFFERED_LOGS),
    );
  }
}
