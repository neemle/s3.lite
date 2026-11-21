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
import { Directive, input, output, signal } from '@angular/core';
import { entriesFromDrop, itemsFromEntries } from '../data/drop-entries';
import { UploadItem } from '../data/transfer-store';

/** Drag and drop target that collects dropped files and whole folders. */
@Directive({
  selector: '[appFileDropZone]',
  host: {
    '[class.drop-active]': 'active()',
    '(dragover)': 'onDragOver($event)',
    '(dragleave)': 'onDragLeave($event)',
    '(drop)': 'onDrop($event)',
  },
})
export class FileDropZone {
  readonly dropDisabled = input(false, { alias: 'appFileDropZoneDisabled' });
  readonly filesDropped = output<UploadItem[]>();
  protected readonly active = signal(false);

  protected onDragOver(event: DragEvent): void {
    if (this.dropDisabled() || !event.dataTransfer?.types.includes('Files')) {
      return;
    }
    event.preventDefault();
    this.active.set(true);
  }

  protected onDragLeave(event: DragEvent): void {
    const host = event.currentTarget as HTMLElement;
    if (!host.contains(event.relatedTarget as Node | null)) {
      this.active.set(false);
    }
  }

  protected onDrop(event: DragEvent): void {
    this.active.set(false);
    if (this.dropDisabled() || !event.dataTransfer) {
      return;
    }
    event.preventDefault();
    const entries = entriesFromDrop(event.dataTransfer);
    void itemsFromEntries(entries).then((items) => {
      if (items.length > 0) {
        this.filesDropped.emit(items);
      }
    });
  }
}
