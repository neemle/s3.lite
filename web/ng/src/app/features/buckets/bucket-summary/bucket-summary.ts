import { DatePipe } from '@angular/common';
import {
  ChangeDetectionStrategy,
  Component,
  computed,
  inject,
  signal,
} from '@angular/core';
import { MatButton } from '@angular/material/button';
import { MatChip, MatChipSet } from '@angular/material/chips';
import { MatDialog } from '@angular/material/dialog';
import { MatFormField, MatLabel } from '@angular/material/form-field';
import {
  MatOption,
  MatSelect,
  MatSelectChange,
} from '@angular/material/select';
import { MatProgressBar } from '@angular/material/progress-bar';
import { BucketAccess } from '../../../api/models/bucket-access';
import { NotificationService } from '../../../core/layout/notification.service';
import { LoadingState } from '../../../shared/loading-state/loading-state';
import {
  BucketQuotaDialog,
  BucketQuotaDialogData,
} from '../bucket-quota-dialog/bucket-quota-dialog';
import { formatBytes, usagePercent } from '../../../shared/bucket-format';
import { BUCKET_SCOPES, BucketPermissions } from '../bucket-permissions';
import { BucketDetailStore } from '../state/bucket-detail-store';
import {
  anonymousSummary,
  encryptionLabel,
  excludedPrefixes,
  lockingLabel,
  prettyPolicy,
  retentionLabel,
  tagEntries,
  versioningLabel,
} from './summary-view';

const EDITABLE_ACCESS: readonly BucketAccess[] = ['PRIVATE', 'PUBLIC'];

/** Summary tab: bucket info, usage against quota, settings and the anonymous access policy. */
@Component({
  selector: 'app-bucket-summary',
  imports: [
    DatePipe,
    LoadingState,
    MatButton,
    MatChip,
    MatChipSet,
    MatFormField,
    MatLabel,
    MatOption,
    MatProgressBar,
    MatSelect,
  ],
  templateUrl: './bucket-summary.html',
  styleUrl: './bucket-summary.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class BucketSummary {
  protected readonly store = inject(BucketDetailStore);
  private readonly permissions = inject(BucketPermissions);
  private readonly dialog = inject(MatDialog);
  private readonly notification = inject(NotificationService);

  protected readonly editableAccess = EDITABLE_ACCESS;
  protected readonly draftAccess = signal<BucketAccess | null>(null);
  protected readonly saving = signal(false);

  private readonly bucket = this.store.name;
  protected readonly canReadPolicy = computed(() =>
    this.allows(BUCKET_SCOPES.getPolicy),
  );
  protected readonly canEditPolicy = computed(() =>
    this.allows(BUCKET_SCOPES.putPolicy),
  );
  protected readonly canEditVersioning = computed(() =>
    this.allows(BUCKET_SCOPES.putVersioning),
  );
  protected readonly canEditQuota = computed(() =>
    this.allows(BUCKET_SCOPES.putQuota),
  );

  protected readonly quota = computed(
    () =>
      this.store.settings().quota?.quota ??
      this.store.info()?.details?.quota?.quota,
  );
  protected readonly percent = computed(() =>
    usagePercent(this.store.info()?.size, this.quota()),
  );
  protected readonly access = computed(
    () => this.draftAccess() ?? this.store.info()?.access,
  );
  protected readonly versioning = computed(() =>
    versioningLabel(this.store.info(), this.store.settings()),
  );
  protected readonly locking = computed(() =>
    lockingLabel(this.store.info(), this.store.settings()),
  );
  protected readonly retention = computed(() =>
    retentionLabel(this.store.settings()),
  );
  protected readonly encryption = computed(() =>
    encryptionLabel(this.store.settings()),
  );
  protected readonly excluded = computed(() =>
    excludedPrefixes(this.store.settings()),
  );
  protected readonly tags = computed(() => tagEntries(this.store.info()));
  protected readonly anonymous = computed(() =>
    anonymousSummary(this.store.info()?.access),
  );
  protected readonly policy = computed(() =>
    prettyPolicy(this.store.info()?.definition),
  );
  protected readonly canSuspend = computed(
    () => this.versioning() !== 'Enabled' || !this.store.lockingEnabled(),
  );

  protected size(bytes: number | undefined): string {
    return formatBytes(bytes);
  }

  protected pickAccess(event: MatSelectChange): void {
    const value = event.value as BucketAccess;
    this.draftAccess.set(value === this.store.info()?.access ? null : value);
  }

  protected saveAccess(): Promise<void> {
    const access = this.draftAccess();
    if (!access) {
      return Promise.resolve();
    }
    return this.run(
      () => this.store.setAccess(access),
      'Access policy updated',
    );
  }

  protected toggleVersioning(): Promise<void> {
    const enable = this.versioning() !== 'Enabled';
    const message = enable ? 'Versioning enabled' : 'Versioning suspended';
    return this.run(() => this.store.setVersioning(enable), message);
  }

  protected editQuota(): void {
    const data: BucketQuotaDialogData = {
      bytes: this.quota(),
      save: (enabled, bytes) => this.store.setQuota(enabled, bytes),
    };
    this.dialog
      .open<BucketQuotaDialog, BucketQuotaDialogData, boolean>(
        BucketQuotaDialog,
        {
          data,
          width: '460px',
        },
      )
      .afterClosed()
      .subscribe((saved) => saved && this.notification.info('Quota updated'));
  }

  private allows(scopes: readonly string[]): boolean {
    return this.permissions.allows(this.bucket(), scopes);
  }

  private async run(
    action: () => Promise<void>,
    success: string,
  ): Promise<void> {
    this.saving.set(true);
    try {
      await action();
      this.draftAccess.set(null);
      this.notification.info(success);
    } catch (error) {
      this.notification.error(error);
    } finally {
      this.saving.set(false);
    }
  }
}
