import { Injectable, inject, signal } from '@angular/core';
import { SignedHttp } from './signed-http.service';

/** What the server tells a user about one of their buckets. */
export interface AccountBucket {
  name: string;
  size: number;
  objects: number;
  created?: string;
  objectHistogram?: Record<string, number>;
  details?: {
    versioning?: boolean;
    versioningSuspended?: boolean;
    locking?: boolean;
    replication?: boolean;
    quota?: { quota: number; size: number };
  };
  access?: { read: boolean; write: boolean };
}

export interface Account {
  AccountName: string;
  Buckets: AccountBucket[] | null;
}

/**
 * What the signed in user may do. The administration area is for those the server lets read its state; everyone else has
 * the files area only. The probe is one call that the server answers with "denied" to a user who is not an administrator.
 */
@Injectable({ providedIn: 'root' })
export class AccessService {
  private readonly http = inject(SignedHttp);

  /** Unknown (null) until the probe ran. */
  readonly isAdmin = signal<boolean | null>(null);

  async probe(): Promise<boolean> {
    try {
      await this.http.json('GET', '/api/v1/info');
      this.isAdmin.set(true);
    } catch {
      this.isAdmin.set(false);
    }
    return this.isAdmin() === true;
  }

  reset(): void {
    this.isAdmin.set(null);
  }

  async account(): Promise<Account> {
    return this.http.json<Account>('GET', '/api/v1/account');
  }
}
