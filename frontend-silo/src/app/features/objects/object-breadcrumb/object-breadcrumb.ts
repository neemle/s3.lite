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
} from '@angular/core';
import { MatIcon } from '@angular/material/icon';
import { RouterLink } from '@angular/router';
import { breadcrumbs } from '../data/object-path';

/** Bucket / folder / subfolder trail; each crumb sets the `prefix` query parameter. */
@Component({
  selector: 'app-object-breadcrumb',
  imports: [RouterLink, MatIcon],
  templateUrl: './object-breadcrumb.html',
  styleUrl: './object-breadcrumb.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class ObjectBreadcrumb {
  readonly bucket = input.required<string>();
  readonly prefix = input('');

  protected readonly crumbs = computed(() => breadcrumbs(this.prefix()));
  protected readonly atRoot = computed(() => this.crumbs().length === 0);
}
