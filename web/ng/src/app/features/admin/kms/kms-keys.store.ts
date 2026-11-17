import { Injectable, inject } from '@angular/core';
import { KmsKeyInfo } from '../../../api/models/kms-key-info';
import { KmsService } from '../../../api/services/kms.service';
import { listState } from '../../../shared/list-state';

/** Server state of the KMS keys: list by pattern and create. */
@Injectable()
export class KmsKeysStore {
  private readonly kms = inject(KmsService);
  private readonly list = listState<KmsKeyInfo>();

  readonly keys = this.list.items;
  readonly loading = this.list.loading;
  readonly error = this.list.error;

  /** An empty pattern lists every key. */
  load(pattern: string): Promise<void> {
    const trimmed = pattern.trim();
    return this.list.load(async () => {
      const res = await this.kms.kmsListKeys({
        pattern: trimmed === '' ? '*' : trimmed,
      });
      return res.results ?? [];
    });
  }

  async create(name: string): Promise<void> {
    await this.kms.kmsCreateKey({ body: { key: name } });
  }
}
