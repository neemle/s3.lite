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
  output,
} from '@angular/core';
import { MatIconButton } from '@angular/material/button';
import { MatIcon } from '@angular/material/icon';
import { MatTooltip } from '@angular/material/tooltip';
import { BucketObject } from '../../../api/models/bucket-object';
import { formatDate, niceBytes } from '../logic/format';
import { ObjectCapabilities } from '../logic/object-capabilities';

export type VersionAction =
  'select' | 'preview' | 'download' | 'share' | 'restore' | 'delete';

export interface VersionEvent {
  readonly action: VersionAction;
  readonly version: BucketObject;
}

interface VersionButton {
  readonly action: Exclude<VersionAction, 'select'>;
  readonly icon: string;
  readonly label: string;
  readonly disabled: boolean;
}

/** One row of the version list (React: FileVersionItem). */
@Component({
  selector: 'app-object-version-item',
  imports: [MatIconButton, MatIcon, MatTooltip],
  templateUrl: './object-version-item.html',
  styleUrl: './object-version-item.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class ObjectVersionItem {
  readonly version = input.required<BucketObject>();
  readonly caps = input.required<ObjectCapabilities>();
  readonly selected = input(false);
  readonly acted = output<VersionEvent>();

  protected readonly badge = computed(() => {
    const version = this.version();
    return version.is_delete_marker
      ? 'Delete marker'
      : version.is_latest
        ? 'Latest'
        : '';
  });
  protected readonly modified = computed(() =>
    formatDate(this.version().last_modified),
  );
  protected readonly size = computed(() => niceBytes(this.version().size));
  protected readonly buttons = computed<VersionButton[]>(() =>
    this.buildButtons(),
  );

  protected emit(action: VersionAction): void {
    this.acted.emit({ action, version: this.version() });
  }

  private buildButtons(): VersionButton[] {
    const { is_delete_marker: marker, is_latest: latest } = this.version();
    const noRead = !!marker || !this.caps().get;
    const buttons: VersionButton[] = [
      {
        action: 'preview',
        icon: 'visibility',
        label: 'Preview',
        disabled: noRead,
      },
      {
        action: 'download',
        icon: 'download',
        label: 'Download this version',
        disabled: noRead,
      },
      {
        action: 'share',
        icon: 'share',
        label: 'Share this version',
        disabled: noRead,
      },
      {
        action: 'restore',
        icon: 'restore',
        label: 'Restore this version',
        disabled: noRead || !!latest,
      },
    ];
    return this.caps().delete
      ? [
          ...buttons,
          {
            action: 'delete',
            icon: 'delete',
            label: 'Delete this version',
            disabled: false,
          },
        ]
      : buttons;
  }
}
