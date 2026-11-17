import { Injectable, inject } from '@angular/core';
import { IdpServerConfiguration } from '../../../api/models/idp-server-configuration';
import { SetIdpResponse } from '../../../api/models/set-idp-response';
import { IdpService } from '../../../api/services/idp.service';
import { ServerRestart } from '../../../core/layout/server-restart';
import { OPENID_TYPE } from '../idp-paths';

/** OpenID identity-provider configurations (`/idp/openid`); writes flag a pending restart. */
@Injectable({ providedIn: 'root' })
export class IdpConfigService {
  private readonly idp = inject(IdpService);
  private readonly restart = inject(ServerRestart);

  async list(): Promise<IdpServerConfiguration[]> {
    const res = await this.idp.listConfigurations({ type: OPENID_TYPE });
    return res.results ?? [];
  }

  get(name: string): Promise<IdpServerConfiguration> {
    return this.idp.getConfiguration({ name, type: OPENID_TYPE });
  }

  async create(name: string, input: string): Promise<void> {
    const res = await this.idp.createConfiguration({
      type: OPENID_TYPE,
      body: { name, input },
    });
    this.flagRestart(res);
  }

  async update(name: string, input: string): Promise<void> {
    const res = await this.idp.updateConfiguration({
      name,
      type: OPENID_TYPE,
      body: { input },
    });
    this.flagRestart(res);
  }

  async remove(name: string): Promise<void> {
    const res = await this.idp.deleteConfiguration({ name, type: OPENID_TYPE });
    this.flagRestart(res);
  }

  private flagRestart(res: SetIdpResponse): void {
    if (res.restart) {
      this.restart.markNeeded();
    }
  }
}
