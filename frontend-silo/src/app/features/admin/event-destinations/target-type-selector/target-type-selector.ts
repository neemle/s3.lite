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
import { MatButton } from '@angular/material/button';
import { MatIcon } from '@angular/material/icon';
import { RouterLink } from '@angular/router';
import { PageHeader } from '../../../../shared/page-header/page-header';
import { TARGETS, TargetCategory, TargetDef } from '../event-target-catalog';

interface TargetGroup {
  readonly title: string;
  readonly targets: readonly TargetDef[];
}

const GROUP_TITLES: Readonly<Record<TargetCategory, string>> = {
  database: 'Databases',
  queue: 'Queues',
  functions: 'Functions',
};

function groupTargets(): TargetGroup[] {
  const categories = Object.keys(GROUP_TITLES) as TargetCategory[];
  return categories.map((category) => ({
    title: GROUP_TITLES[category],
    targets: TARGETS.filter((target) => target.category === category),
  }));
}

/** Choose the notification target type to configure. */
@Component({
  selector: 'app-target-type-selector',
  imports: [MatButton, MatIcon, PageHeader, RouterLink],
  templateUrl: './target-type-selector.html',
  styleUrl: './target-type-selector.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class TargetTypeSelector {
  protected readonly groups = groupTargets();
}
