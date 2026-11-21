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
import { BucketObject } from '../../../api/models/bucket-object';
import { ObjectCapabilities } from '../logic/object-capabilities';
import {
  ObjectVersionItem,
  VersionEvent,
} from '../object-version-item/object-version-item';

/** Every version of the object, newest first; rows report what the user asked for. */
@Component({
  selector: 'app-object-versions',
  imports: [ObjectVersionItem],
  templateUrl: './object-versions.html',
  styleUrl: './object-versions.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class ObjectVersions {
  readonly versions = input.required<readonly BucketObject[]>();
  readonly caps = input.required<ObjectCapabilities>();
  /** Version id shown in the panel; empty means the latest one. */
  readonly selectedId = input('');
  readonly acted = output<VersionEvent>();

  protected isSelected(version: BucketObject): boolean {
    const id = this.selectedId();
    return id ? version.version_id === id : !!version.is_latest;
  }
}
