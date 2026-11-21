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
import { ChangeDetectionStrategy, Component } from '@angular/core';
import { MatIcon } from '@angular/material/icon';
import { injectBucketName } from '../../common/bucket-route/bucket-route';
import { TabSection } from '../../common/tab-section/tab-section';

/**
 * Lifecycle (ILM) rules tab. STUB: swagger.yml of this deployment has no lifecycle or tier
 * operations (and the React console has no such tab either), so there is nothing to list,
 * add, edit or delete yet. Replace the body with a store and a table once the API exists.
 */
@Component({
  selector: 'app-bucket-lifecycle-tab',
  imports: [MatIcon, TabSection],
  templateUrl: './lifecycle-tab.html',
  styleUrl: './lifecycle-tab.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class LifecycleTab {
  protected readonly bucket = injectBucketName();
}
