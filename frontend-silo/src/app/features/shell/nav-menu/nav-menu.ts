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
  inject,
} from '@angular/core';
import { MatIcon } from '@angular/material/icon';
import {
  MatListItem,
  MatListItemIcon,
  MatNavList,
} from '@angular/material/list';
import { RouterLink, RouterLinkActive } from '@angular/router';
import { SessionStore } from '../../../core/auth/session-store';
import { PermissionService } from '../../../core/permissions/permission.service';
import { CONSOLE_UI_RESOURCE } from '../../../core/permissions/scopes';
import { MENU } from './menu.config';
import { visibleMenu } from './visible-menu';

@Component({
  selector: 'app-nav-menu',
  imports: [
    MatIcon,
    MatListItem,
    MatListItemIcon,
    MatNavList,
    RouterLink,
    RouterLinkActive,
  ],
  templateUrl: './nav-menu.html',
  styleUrl: './nav-menu.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class NavMenu {
  private readonly session = inject(SessionStore);
  private readonly permissions = inject(PermissionService);

  protected readonly groups = computed(() =>
    visibleMenu(MENU, this.session.features(), (scopes) =>
      this.permissions.has(CONSOLE_UI_RESOURCE, scopes),
    ),
  );
}
