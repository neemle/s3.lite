// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { Injectable, inject } from '@angular/core';
import { NofiticationService } from '../../api/models/nofitication-service';
import { NotificationEndpoint } from '../../api/models/notification-endpoint';
import { NotificationEndpointItem } from '../../api/models/notification-endpoint-item';
import { SetNotificationEndpointResponse } from '../../api/models/set-notification-endpoint-response';
import { AdminApi } from '../admin-api';
import { ConfigApi } from '../config/config-api';
import { ConfigText } from '../config/config-text';

/** The targets the server sends bucket events to: the ARNs a bucket can subscribe with, their state, and new targets. */
@Injectable({ providedIn: 'root' })
export class NotificationTargets {
  private readonly admin = inject(AdminApi);
  private readonly config = inject(ConfigApi);

  /** The ARNs of the targets that are up and running. */
  async arns(): Promise<string[]> {
    return (await this.admin.info()).sqsARN ?? [];
  }

  /** Every target by service and name with its state (`online` or `offline`). */
  async endpoints(): Promise<NotificationEndpointItem[]> {
    const groups = (await this.admin.info()).services?.notifications ?? [];
    return groups.flatMap((group) =>
      Object.entries(group).flatMap(([service, targets]) =>
        targets.flatMap((target) =>
          Object.entries(target).map(([name, state]): NotificationEndpointItem => ({ service: service as NofiticationService, account_id: name, status: state.status })),
        ),
      ),
    );
  }

  /** Saves a target in the config of the server; it works after the next restart. */
  async add(endpoint: NotificationEndpoint): Promise<SetNotificationEndpointResponse> {
    const pairs = Object.entries(endpoint.properties).map(([key, value]) => ({ key, value }));
    const { restart } = await this.config.set(ConfigText.line(`notify_${endpoint.service}:${endpoint.account_id}`, pairs));
    return { account_id: endpoint.account_id, properties: endpoint.properties, restart, service: endpoint.service };
  }
}
