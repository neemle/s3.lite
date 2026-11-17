import {
  ChangeDetectionStrategy,
  Component,
  computed,
  effect,
  inject,
  input,
  untracked,
} from '@angular/core';
import { MatButton } from '@angular/material/button';
import { MatDialog } from '@angular/material/dialog';
import { MatIcon } from '@angular/material/icon';
import { MatTabLink, MatTabNav, MatTabNavPanel } from '@angular/material/tabs';
import {
  Router,
  RouterLink,
  RouterLinkActive,
  RouterOutlet,
} from '@angular/router';
import { SessionStore } from '../../../core/auth/session-store';
import { NotificationService } from '../../../core/layout/notification.service';
import { ErrorBanner } from '../../../shared/error-banner/error-banner';
import { PageHeader } from '../../../shared/page-header/page-header';
import {
  BucketDeleteDialog,
  BucketDeleteDialogData,
} from '../bucket-delete-dialog/bucket-delete-dialog';
import { BUCKET_SCOPES, BucketPermissions } from '../bucket-permissions';
import { BucketDetailStore } from '../state/bucket-detail-store';
import { bucketTabs } from './bucket-tabs';

/** Page shell of `buckets/:bucket`: title, actions and the tab navigation around the child routes. */
@Component({
  selector: 'app-bucket-details',
  imports: [
    ErrorBanner,
    MatButton,
    MatIcon,
    MatTabLink,
    MatTabNav,
    MatTabNavPanel,
    PageHeader,
    RouterLink,
    RouterLinkActive,
    RouterOutlet,
  ],
  providers: [BucketDetailStore],
  templateUrl: './bucket-details.html',
  styleUrl: './bucket-details.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class BucketDetails {
  /** The `:bucket` route parameter (component input binding). */
  readonly bucket = input.required<string>();

  protected readonly store = inject(BucketDetailStore);
  protected readonly permissions = inject(BucketPermissions);
  private readonly session = inject(SessionStore);
  private readonly dialog = inject(MatDialog);
  private readonly router = inject(Router);
  private readonly notification = inject(NotificationService);

  protected readonly canDelete = computed(() =>
    this.permissions.canDelete(this.bucket()),
  );
  protected readonly canReadPolicy = computed(() =>
    this.permissions.allows(this.bucket(), BUCKET_SCOPES.getPolicy),
  );
  protected readonly tabs = computed(() =>
    bucketTabs(
      this.permissions,
      this.bucket(),
      this.session.session()?.distributedMode === true,
    ),
  );

  constructor() {
    effect(() => {
      const name = this.bucket();
      untracked(() => void this.store.select(name));
    });
  }

  protected remove(): void {
    const data: BucketDeleteDialogData = {
      name: this.bucket(),
      action: () => this.store.remove(),
    };
    this.dialog
      .open<BucketDeleteDialog, BucketDeleteDialogData, boolean>(
        BucketDeleteDialog,
        { data },
      )
      .afterClosed()
      .subscribe((done) => {
        if (done) {
          this.notification.info(`Bucket ${this.bucket()} deleted`);
          void this.router.navigate(['/buckets']);
        }
      });
  }
}
