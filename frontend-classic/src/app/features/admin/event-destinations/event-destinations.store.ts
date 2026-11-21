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
import { Injectable, inject } from '@angular/core';
import { NotificationEndpointItem } from '../../../api/models/notification-endpoint-item';
import { ConfigurationService } from '../../../api/services/configuration.service';
import { ServerRestart } from '../../../core/layout/server-restart';
import { listState } from '../../../shared/list-state';
import { configKeyForService } from './event-target-catalog';

/** One configured notification target as shown in the list. */
export interface Destination {
  readonly serviceName: string;
  readonly configKey: string;
  readonly accountId: string;
  readonly status: string;
}

export interface KeyValue {
  readonly key: string;
  readonly value: string;
}

function toDestination(item: NotificationEndpointItem): Destination {
  const service = item.service ?? '';
  const accountId = item.account_id ?? '';
  return {
    serviceName: `${service}:${accountId}`,
    configKey: configKeyForService(service),
    accountId,
    status: item.status ?? '',
  };
}

/** Server state of the notification targets (list, create or replace, reset). */
@Injectable()
export class EventDestinationsStore {
  private readonly configs = inject(ConfigurationService);
  private readonly restart = inject(ServerRestart);
  private readonly list = listState<Destination>();

  readonly destinations = this.list.items;
  readonly loading = this.list.loading;
  readonly error = this.list.error;

  load(): Promise<void> {
    return this.list.load(async () => {
      const res = await this.configs.notificationEndpointList();
      return (res.notification_endpoints ?? []).map(toDestination);
    });
  }

  /** Writes `<configKey>:<identifier>`; empty values are not sent. */
  async save(
    configKey: string,
    identifier: string,
    values: readonly KeyValue[],
  ): Promise<void> {
    const res = await this.configs.setConfig({
      name: `${configKey}:${identifier}`,
      body: { key_values: values.filter((kv) => kv.value !== '') },
    });
    if (res.restart !== false) {
      this.restart.markNeeded();
    }
  }

  async remove(destination: Destination): Promise<void> {
    const res = await this.configs.resetConfig({
      name: `${destination.configKey}:${destination.accountId}`,
    });
    if (res.restart !== false) {
      this.restart.markNeeded();
    }
    await this.load();
  }
}
