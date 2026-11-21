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
  signal,
} from '@angular/core';
import { MatIconButton } from '@angular/material/button';
import { MatIcon } from '@angular/material/icon';
import { MatProgressBar } from '@angular/material/progress-bar';
import { Transfer, TransferStore } from '../data/transfer-store';

/** Floating queue of uploads and downloads with progress, cancel and clear. */
@Component({
  selector: 'app-transfer-panel',
  imports: [MatIcon, MatIconButton, MatProgressBar],
  templateUrl: './transfer-panel.html',
  styleUrl: './transfer-panel.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class TransferPanel {
  protected readonly store = inject(TransferStore);
  protected readonly collapsed = signal(false);

  protected active(transfer: Transfer): boolean {
    return transfer.status === 'queued' || transfer.status === 'active';
  }

  protected icon(transfer: Transfer): string {
    return transfer.kind === 'upload' ? 'upload' : 'download';
  }
}
