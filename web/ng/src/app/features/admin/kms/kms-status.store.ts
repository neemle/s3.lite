import { Injectable, computed, inject } from '@angular/core';
import { KmsApIsResponse } from '../../../api/models/kms-ap-is-response';
import { KmsMetricsResponse } from '../../../api/models/kms-metrics-response';
import { KmsStatusResponse } from '../../../api/models/kms-status-response';
import { KmsVersionResponse } from '../../../api/models/kms-version-response';
import { KmsService } from '../../../api/services/kms.service';
import { section } from './kms-section';

/** The built-in single-key backend has no metrics, API list or version to show. */
const SECRET_KEY_BACKEND = 'SecretKey';

/** Server state of the KMS status page: status, version, metrics and supported APIs. */
@Injectable()
export class KmsStatusStore {
  private readonly kms = inject(KmsService);

  readonly status = section<KmsStatusResponse>();
  readonly version = section<KmsVersionResponse>();
  readonly metrics = section<KmsMetricsResponse>();
  readonly apis = section<KmsApIsResponse>();

  /** Whether the KMS is the plain secret-key backend (detail endpoints unavailable). */
  readonly secretKey = computed(
    () => this.status.value()?.name === SECRET_KEY_BACKEND,
  );

  loadStatus(): Promise<void> {
    return this.status.load(() => this.kms.kmsStatus());
  }

  /** Loads the sections the user may see; the detail sections need a real KMS. */
  loadDetails(allowed: {
    version: boolean;
    metrics: boolean;
    apis: boolean;
  }): Promise<unknown> {
    return Promise.all([
      allowed.version && this.version.load(() => this.kms.kmsVersion()),
      allowed.metrics && this.metrics.load(() => this.kms.kmsMetrics()),
      allowed.apis && this.apis.load(() => this.kms.kmsapIs()),
    ]);
  }
}
