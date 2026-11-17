import { Injectable, computed, inject, signal } from '@angular/core';
import { AdminInfoResponse } from '../../../api/models/admin-info-response';
import { SystemService } from '../../../api/services/system.service';
import { toApiFailure } from '../../../core/http/api-failure';

/** Server state of the metrics page: GET /admin/info (servers, drives, usage, Prometheus state). */
@Injectable({ providedIn: 'root' })
export class MetricsStore {
  private readonly api = inject(SystemService);
  private readonly infoState = signal<AdminInfoResponse | null>(null);
  private readonly loadingState = signal(false);
  private readonly errorState = signal<string | null>(null);

  readonly info = this.infoState.asReadonly();
  readonly loading = this.loadingState.asReadonly();
  readonly error = this.errorState.asReadonly();
  readonly advancedStatus = computed(
    () => this.infoState()?.advancedMetricsStatus ?? 'not configured',
  );

  async load(): Promise<void> {
    this.loadingState.set(true);
    this.errorState.set(null);
    try {
      this.infoState.set(await this.api.adminInfo());
    } catch (error) {
      this.errorState.set(toApiFailure(error).message);
    } finally {
      this.loadingState.set(false);
    }
  }
}
