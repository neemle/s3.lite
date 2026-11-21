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
import {
  MatSidenav,
  MatSidenavContainer,
  MatSidenavContent,
} from '@angular/material/sidenav';
import { RouterOutlet } from '@angular/router';
import { SessionStore } from '../../../core/auth/session-store';
import { LayoutState } from '../../../core/layout/layout-state';
import { AppHeader } from '../app-header/app-header';
import { NavMenu } from '../nav-menu/nav-menu';
import { RestartBanner } from '../restart-banner/restart-banner';

/** Frame of every authenticated page: header, permission-filtered navigation, restart banner. */
@Component({
  selector: 'app-shell-layout',
  imports: [
    AppHeader,
    MatSidenav,
    MatSidenavContainer,
    MatSidenavContent,
    NavMenu,
    RestartBanner,
    RouterOutlet,
  ],
  templateUrl: './shell-layout.html',
  styleUrl: './shell-layout.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class ShellLayout {
  protected readonly layout = inject(LayoutState);
  private readonly session = inject(SessionStore);

  protected readonly showMenu = computed(() => {
    const features = this.session.features();
    return !features.hideMenu && !features.objectBrowserOnly;
  });
}
