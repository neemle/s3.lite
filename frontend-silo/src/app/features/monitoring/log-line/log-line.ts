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
  input,
  signal,
} from '@angular/core';
import { MatIcon } from '@angular/material/icon';
import {
  ConsoleLog,
  logDetails,
  logEpoch,
  logTitle,
  stripAnsi,
} from '../data/console-log';
import { formatDateTime } from '../data/format';

/** One console log entry: a summary row that expands to the full message or error details. */
@Component({
  selector: 'app-log-line',
  imports: [MatIcon],
  templateUrl: './log-line.html',
  styleUrl: './log-line.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class LogLine {
  readonly log = input.required<ConsoleLog>();
  protected readonly open = signal(false);

  protected readonly time = computed(() => {
    const epoch = logEpoch(this.log().time);
    return epoch === null ? 'n/a' : formatDateTime(epoch);
  });
  protected readonly title = computed(() => logTitle(this.log()));
  protected readonly message = computed(() => stripAnsi(this.log().consoleMsg));
  protected readonly details = computed(() => logDetails(this.log()));

  protected toggle(): void {
    this.open.update((value) => !value);
  }
}
