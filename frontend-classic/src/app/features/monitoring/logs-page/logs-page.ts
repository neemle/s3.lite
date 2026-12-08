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
  OnInit,
  computed,
  inject,
  signal,
} from '@angular/core';
import { MatButton } from '@angular/material/button';
import { MatFormField, MatLabel } from '@angular/material/form-field';
import { MatIcon } from '@angular/material/icon';
import { MatInput } from '@angular/material/input';
import { MatOption, MatSelect } from '@angular/material/select';
import { PermissionService } from '../../../core/permissions/permission.service';
import { SCOPES } from '../../../core/permissions/scopes';
import { ErrorBanner } from '../../../shared/error-banner/error-banner';
import { PageHeader } from '../../../shared/page-header/page-header';
import { ConsoleLogStore } from '../data/console-log-store';
import { LogLine } from '../log-line/log-line';

/** Rendering cap: the buffer keeps more, the DOM only shows the newest entries. */
const MAX_RENDERED = 500;

export const LOG_TYPES = [
  { value: 'all', label: 'All Log Types' },
  { value: 's3lite', label: 's3.lite' },
  { value: 'application', label: 'Application' },
] as const;

/** Live console log viewer over `/ws/console` with node, type, user agent and text filters. */
@Component({
  selector: 'app-logs-page',
  imports: [
    ErrorBanner,
    LogLine,
    MatButton,
    MatFormField,
    MatIcon,
    MatInput,
    MatLabel,
    MatOption,
    MatSelect,
    PageHeader,
  ],
  providers: [ConsoleLogStore],
  templateUrl: './logs-page.html',
  styleUrl: './logs-page.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class LogsPage implements OnInit {
  protected readonly store = inject(ConsoleLogStore);
  private readonly permissions = inject(PermissionService);

  protected readonly logTypes = LOG_TYPES;
  protected readonly logType = signal<string>('all');
  protected readonly node = signal('all');
  protected readonly allowed = () =>
    this.permissions.can(SCOPES.adminConsoleLog);
  protected readonly rendered = computed(() =>
    this.store.visible().slice(0, MAX_RENDERED),
  );

  ngOnInit(): void {
    if (this.allowed()) {
      void this.store.loadNodes();
    }
  }

  protected toggle(): void {
    if (this.store.started()) {
      this.store.stop();
    } else {
      this.store.start(this.logType(), this.node());
    }
  }

  protected filter(event: Event): void {
    this.store.filterText.set((event.target as HTMLInputElement).value);
  }
}
