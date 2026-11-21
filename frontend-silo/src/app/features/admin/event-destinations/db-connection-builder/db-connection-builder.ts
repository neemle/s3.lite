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
  effect,
  input,
  model,
  signal,
} from '@angular/core';
import { FormsModule } from '@angular/forms';
import { MatFormField, MatLabel } from '@angular/material/form-field';
import { MatInput } from '@angular/material/input';
import { MatOption, MatSelect } from '@angular/material/select';
import { MatSlideToggle } from '@angular/material/slide-toggle';
import {
  DbConnection,
  EMPTY_CONNECTION,
  composeConnection,
} from '../db-connection';

interface PartInput {
  readonly key: keyof DbConnection;
  readonly label: string;
  readonly secret?: boolean;
}

const PARTS: readonly PartInput[] = [
  { key: 'host', label: 'Hostname' },
  { key: 'port', label: 'Port' },
  { key: 'database', label: 'Database Name' },
  { key: 'user', label: 'User' },
  { key: 'password', label: 'Password', secret: true },
];

/** Builds the Postgres connection string / MySQL DSN from its parts, or takes it verbatim. */
@Component({
  selector: 'app-db-connection-builder',
  imports: [
    FormsModule,
    MatFormField,
    MatInput,
    MatLabel,
    MatOption,
    MatSelect,
    MatSlideToggle,
  ],
  templateUrl: './db-connection-builder.html',
  styleUrl: './db-connection-builder.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class DbConnectionBuilder {
  /** Config subsystem, `notify_postgres` or `notify_mysql`. */
  readonly configKey = input.required<string>();
  /** The composed (or manually typed) connection string. */
  readonly connectionString = model('');

  protected readonly parts = PARTS;
  protected readonly manual = signal(false);
  protected readonly connection = signal<DbConnection>(EMPTY_CONNECTION);
  protected readonly isPostgres = computed(
    () => this.configKey() === 'notify_postgres',
  );
  protected readonly label = computed(() =>
    this.isPostgres() ? 'Connection String' : 'DSN String',
  );

  constructor() {
    effect(() => {
      if (!this.manual()) {
        this.connectionString.set(
          composeConnection(this.configKey(), this.connection()),
        );
      }
    });
  }

  protected setPart(key: keyof DbConnection, value: string): void {
    this.connection.update((current) => ({ ...current, [key]: value }));
  }
}
