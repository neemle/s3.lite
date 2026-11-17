import {
  ChangeDetectionStrategy,
  Component,
  effect,
  inject,
  untracked,
} from '@angular/core';
import { MatIcon } from '@angular/material/icon';
import { MatTableModule } from '@angular/material/table';
import { MatTab, MatTabGroup } from '@angular/material/tabs';
import { RouterLink } from '@angular/router';
import { ErrorBanner } from '../../../../shared/error-banner/error-banner';
import { LoadingState } from '../../../../shared/loading-state/loading-state';
import { bucketCan, consoleCan } from '../../common/bucket-access';
import { injectBucketName } from '../../common/bucket-route/bucket-route';
import { BUCKET_ACCESS } from '../../common/bucket-scopes';
import { TabSection } from '../../common/tab-section/tab-section';
import { AccessAuditStore } from '../access-audit.store';

/** Which policies and users are authorised to access the bucket (links to their pages). */
@Component({
  selector: 'app-bucket-access-audit-tab',
  imports: [
    ErrorBanner,
    LoadingState,
    MatIcon,
    MatTab,
    MatTabGroup,
    MatTableModule,
    RouterLink,
    TabSection,
  ],
  providers: [AccessAuditStore],
  templateUrl: './access-audit-tab.html',
  styleUrl: './access-audit-tab.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class AccessAuditTab {
  protected readonly store = inject(AccessAuditStore);
  protected readonly bucket = injectBucketName();
  protected readonly canListPolicies = bucketCan(
    this.bucket,
    BUCKET_ACCESS.listPolicies,
  );
  protected readonly canListUsers = bucketCan(
    this.bucket,
    BUCKET_ACCESS.listUsers,
  );
  protected readonly canOpenPolicy = consoleCan(BUCKET_ACCESS.openPolicy);
  protected readonly canOpenUser = consoleCan(BUCKET_ACCESS.openUser);
  protected readonly columns = ['name', 'open'];

  constructor() {
    effect(() => {
      const bucket = this.bucket();
      if (bucket && this.canListPolicies()) {
        untracked(() => void this.store.loadPolicies(bucket));
      }
    });
    effect(() => {
      const bucket = this.bucket();
      if (bucket && this.canListUsers()) {
        untracked(() => void this.store.loadUsers(bucket));
      }
    });
  }
}
