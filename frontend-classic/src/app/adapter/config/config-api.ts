// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { Injectable, inject } from '@angular/core';
import { SignedHttp } from '../signing/signed-http';

/** What a change of the config says: whether the server has to restart before it takes effect. */
export interface ConfigChange {
  restart: boolean;
}

/** The config calls of the admin REST API (`/api/v1/config/kv`): keys of one subsystem and target as text. */
@Injectable({ providedIn: 'root' })
export class ConfigApi {
  private readonly http = inject(SignedHttp);

  /** Sets the keys the line names (`notify_webhook:1 endpoint=http://host/`). */
  set(line: string): Promise<ConfigChange> {
    return this.send('PUT', line);
  }

  /** Puts a target back to its defaults (`notify_webhook:1`), which removes a target that is not the default one. */
  reset(target: string): Promise<ConfigChange> {
    return this.send('DELETE', target);
  }

  private async send(method: string, text: string): Promise<ConfigChange> {
    const response = await this.http.send(method, '/api/v1/config/kv', { body: text, headers: { 'content-type': 'text/plain' } });
    return JSON.parse(await response.text()) as ConfigChange;
  }
}
