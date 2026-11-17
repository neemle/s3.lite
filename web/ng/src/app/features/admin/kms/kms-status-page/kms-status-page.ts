import { ChangeDetectionStrategy, Component, inject } from '@angular/core';
import { MatIcon } from '@angular/material/icon';
import { ErrorBanner } from '../../../../shared/error-banner/error-banner';
import { LoadingState } from '../../../../shared/loading-state/loading-state';
import { PageHeader } from '../../../../shared/page-header/page-header';
import { ADMIN_SCOPES } from '../../common/admin-scopes';
import { kmsCan } from '../../common/kms-access';
import { KmsMetricsPanel } from '../kms-metrics-panel/kms-metrics-panel';
import { KmsStatusStore } from '../kms-status.store';

/** Encryption (KMS) status: endpoints, version, request metrics and supported APIs. */
@Component({
  selector: 'app-kms-status-page',
  imports: [ErrorBanner, KmsMetricsPanel, LoadingState, MatIcon, PageHeader],
  providers: [KmsStatusStore],
  templateUrl: './kms-status-page.html',
  styleUrl: './kms-status-page.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class KmsStatusPage {
  protected readonly store = inject(KmsStatusStore);
  protected readonly canStatus = kmsCan(ADMIN_SCOPES.kmsStatus);
  protected readonly canMetrics = kmsCan(ADMIN_SCOPES.kmsMetrics);
  protected readonly canApis = kmsCan(ADMIN_SCOPES.kmsApis);
  protected readonly canVersion = kmsCan(ADMIN_SCOPES.kmsVersion);

  constructor() {
    void this.init();
  }

  private async init(): Promise<void> {
    if (!this.canStatus()) {
      return;
    }
    await this.store.loadStatus();
    if (this.store.status.value() && !this.store.secretKey()) {
      await this.store.loadDetails({
        version: this.canVersion(),
        metrics: this.canMetrics(),
        apis: this.canApis(),
      });
    }
  }
}
