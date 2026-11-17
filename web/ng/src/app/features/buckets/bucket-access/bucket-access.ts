import {
  ChangeDetectionStrategy,
  Component,
  computed,
  effect,
  inject,
  untracked,
} from '@angular/core';
import { MatButton, MatIconButton } from '@angular/material/button';
import { MatDialog } from '@angular/material/dialog';
import { MatIcon } from '@angular/material/icon';
import { MatTooltip } from '@angular/material/tooltip';
import { RouterLink } from '@angular/router';
import { NotificationService } from '../../../core/layout/notification.service';
import { ErrorBanner } from '../../../shared/error-banner/error-banner';
import { LoadingState } from '../../../shared/loading-state/loading-state';
import {
  AccessRuleDialog,
  AccessRuleDialogData,
} from '../access-rule-dialog/access-rule-dialog';
import { BUCKET_SCOPES, BucketPermissions } from '../bucket-permissions';
import { BucketAccessStore } from '../state/bucket-access-store';
import { BucketDetailStore } from '../state/bucket-detail-store';

/** Access tab: policies and users that reach the bucket, plus anonymous prefix rules. */
@Component({
  selector: 'app-bucket-access',
  imports: [
    ErrorBanner,
    LoadingState,
    MatButton,
    MatIcon,
    MatIconButton,
    MatTooltip,
    RouterLink,
  ],
  providers: [BucketAccessStore],
  templateUrl: './bucket-access.html',
  styleUrl: './bucket-access.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class BucketAccess {
  protected readonly store = inject(BucketAccessStore);
  private readonly detail = inject(BucketDetailStore);
  private readonly permissions = inject(BucketPermissions);
  private readonly dialog = inject(MatDialog);
  private readonly notification = inject(NotificationService);

  protected readonly canEditRules = computed(() =>
    this.permissions.allows(this.detail.name(), BUCKET_SCOPES.putPolicy),
  );

  constructor() {
    effect(() => {
      const bucket = this.detail.name();
      if (bucket) {
        untracked(() => void this.store.load(bucket));
      }
    });
  }

  protected addRule(): void {
    const bucket = this.detail.name();
    const data: AccessRuleDialogData = {
      save: (prefix, access) => this.store.setRule(bucket, prefix, access),
    };
    this.dialog
      .open<AccessRuleDialog, AccessRuleDialogData, boolean>(AccessRuleDialog, {
        data,
        width: '480px',
      })
      .afterClosed()
      .subscribe(
        (saved) => saved && this.notification.info('Access rule saved'),
      );
  }

  protected async removeRule(prefix: string): Promise<void> {
    try {
      await this.store.deleteRule(this.detail.name(), prefix);
      this.notification.info('Access rule removed');
    } catch (error) {
      this.notification.error(error);
    }
  }
}
