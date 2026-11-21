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
  input,
  signal,
} from '@angular/core';
import { FormsModule } from '@angular/forms';
import { MatButton } from '@angular/material/button';
import { MatFormField, MatHint, MatLabel } from '@angular/material/form-field';
import { MatIcon } from '@angular/material/icon';
import { MatInput } from '@angular/material/input';
import { Router, RouterLink } from '@angular/router';
import { NotificationService } from '../../../../core/layout/notification.service';
import { PageHeader } from '../../../../shared/page-header/page-header';
import { DbConnectionBuilder } from '../db-connection-builder/db-connection-builder';
import { EventDestinationsStore, KeyValue } from '../event-destinations.store';
import { targetByConfigKey } from '../event-target-catalog';
import {
  CONNECTION_KEY,
  FieldDef,
  TARGET_FIELDS,
} from '../event-target-fields';
import { TargetField } from '../target-field/target-field';

type Values = Readonly<Partial<Record<string, string>>>;

function missingRequired(fields: readonly FieldDef[], values: Values): boolean {
  return fields.some((f) => f.required && (values[f.name] ?? '').trim() === '');
}

/** Create (or replace) one notification target through SetConfig `<notify_x>:<identifier>`. */
@Component({
  selector: 'app-add-destination',
  imports: [
    DbConnectionBuilder,
    FormsModule,
    MatButton,
    MatFormField,
    MatHint,
    MatIcon,
    MatInput,
    MatLabel,
    PageHeader,
    RouterLink,
    TargetField,
  ],
  providers: [EventDestinationsStore],
  templateUrl: './add-destination.html',
  styleUrl: './add-destination.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class AddDestination {
  /** Route param `:service`, a config subsystem such as `notify_webhook`. */
  readonly service = input('');

  private readonly store = inject(EventDestinationsStore);
  private readonly notify = inject(NotificationService);
  private readonly router = inject(Router);

  protected readonly identifier = signal('');
  protected readonly values = signal<Values>({});
  protected readonly connection = signal('');
  protected readonly saving = signal(false);

  protected readonly target = computed(() => targetByConfigKey(this.service()));
  protected readonly fields = computed(
    () => TARGET_FIELDS[this.service()] ?? [],
  );
  protected readonly connectionKey = computed(
    () => CONNECTION_KEY[this.service()],
  );
  protected readonly valid = computed(
    () =>
      this.identifier().trim() !== '' &&
      (!this.connectionKey() || this.connection().trim() !== '') &&
      !missingRequired(this.fields(), this.values()),
  );

  protected setValue(name: string, value: string): void {
    this.values.update((current) => ({ ...current, [name]: value }));
  }

  private keyValues(): KeyValue[] {
    const values = this.values();
    const typed = this.fields().map((f) => ({
      key: f.name,
      value: (values[f.name] ?? '').trim(),
    }));
    const key = this.connectionKey();
    return key ? [{ key, value: this.connection().trim() }, ...typed] : typed;
  }

  protected async save(): Promise<void> {
    if (!this.valid() || this.saving()) {
      return;
    }
    this.saving.set(true);
    try {
      await this.store.save(
        this.service(),
        this.identifier().trim(),
        this.keyValues(),
      );
      this.notify.info(
        'Event destination saved, restart the server to apply it',
      );
      await this.router.navigateByUrl('/settings/event-destinations');
    } catch (failure) {
      this.notify.error(failure);
      this.saving.set(false);
    }
  }
}
