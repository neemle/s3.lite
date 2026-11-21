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
  Directive,
  TemplateRef,
  ViewContainerRef,
  computed,
  effect,
  inject,
  input,
} from '@angular/core';
import { PermissionService } from '../../core/permissions/permission.service';
import { CONSOLE_UI_RESOURCE } from '../../core/permissions/scopes';

/**
 * Structural gate on the session permissions.
 *
 *   <button *appHasPermission="'s3:CreateBucket'">Create</button>
 *   <div *appHasPermission="['admin:ListUsers']; resource: 'my-bucket'; matchAll: true">...</div>
 */
@Directive({ selector: '[appHasPermission]' })
export class HasPermission {
  readonly scopes = input.required<string | readonly string[]>({
    alias: 'appHasPermission',
  });
  readonly resource = input<string | readonly string[]>(CONSOLE_UI_RESOURCE, {
    alias: 'appHasPermissionResource',
  });
  readonly matchAll = input(false, { alias: 'appHasPermissionMatchAll' });

  private readonly template = inject(TemplateRef);
  private readonly container = inject(ViewContainerRef);
  private readonly permissions = inject(PermissionService);
  private readonly allowed = computed(() => {
    const scopes = this.scopes();
    return this.permissions.has(
      this.resource(),
      typeof scopes === 'string' ? [scopes] : scopes,
      {
        matchAll: this.matchAll(),
      },
    );
  });

  constructor() {
    effect(() => {
      this.container.clear();
      if (this.allowed()) {
        this.container.createEmbeddedView(this.template);
      }
    });
  }
}
