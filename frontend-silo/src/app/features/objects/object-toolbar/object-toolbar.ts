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
  input,
  output,
} from '@angular/core';
import { FormsModule } from '@angular/forms';
import { MatButton, MatIconButton } from '@angular/material/button';
import {
  MatFormField,
  MatLabel,
  MatPrefix,
} from '@angular/material/form-field';
import { MatIcon } from '@angular/material/icon';
import { MatInput } from '@angular/material/input';
import { MatMenu, MatMenuItem, MatMenuTrigger } from '@angular/material/menu';
import { MatSlideToggle } from '@angular/material/slide-toggle';
import { MatTooltip } from '@angular/material/tooltip';
import { itemsFromFileList } from '../data/drop-entries';
import { UploadItem } from '../data/transfer-store';

/** Search, listing toggles and the object actions (upload, folder, download, delete). */
@Component({
  selector: 'app-object-toolbar',
  imports: [
    FormsModule,
    MatButton,
    MatIconButton,
    MatFormField,
    MatLabel,
    MatPrefix,
    MatIcon,
    MatInput,
    MatMenu,
    MatMenuItem,
    MatMenuTrigger,
    MatSlideToggle,
    MatTooltip,
  ],
  templateUrl: './object-toolbar.html',
  styleUrl: './object-toolbar.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class ObjectToolbar {
  readonly search = input('');
  readonly versions = input(false);
  readonly showDeleted = input(false);
  readonly selectedCount = input(0);
  readonly canUpload = input(false);
  readonly canDownload = input(false);
  readonly canDelete = input(false);
  readonly canList = input(true);

  readonly searchChange = output<string>();
  readonly versionsChange = output<boolean>();
  readonly showDeletedChange = output<boolean>();
  readonly refresh = output<void>();
  readonly createFolder = output<void>();
  readonly download = output<void>();
  readonly remove = output<void>();
  readonly uploads = output<UploadItem[]>();

  protected pick(event: Event): void {
    const input = event.target as HTMLInputElement;
    const items = itemsFromFileList(input.files);
    input.value = '';
    if (items.length > 0) {
      this.uploads.emit(items);
    }
  }
}
