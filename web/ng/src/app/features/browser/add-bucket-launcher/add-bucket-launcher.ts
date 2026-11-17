import { ChangeDetectionStrategy, Component, inject } from '@angular/core';
import { MatDialog } from '@angular/material/dialog';
import { ActivatedRoute, Router } from '@angular/router';
import { NotificationService } from '../../../core/layout/notification.service';
import { CreateBucketDialog } from '../../../shared/create-bucket-dialog/create-bucket-dialog';

/**
 * Route `browser/add-bucket`: opens the shared create-bucket dialog over the bucket list and
 * returns to `browser` when it closes.
 */
@Component({
  selector: 'app-add-bucket-launcher',
  template: '',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class AddBucketLauncher {
  private readonly dialog = inject(MatDialog);
  private readonly router = inject(Router);
  private readonly route = inject(ActivatedRoute);
  private readonly notification = inject(NotificationService);

  constructor() {
    this.dialog
      .open<CreateBucketDialog, void, string>(CreateBucketDialog, {
        width: '560px',
      })
      .afterClosed()
      .subscribe((name) => {
        if (name) {
          this.notification.info(`Bucket ${name} created`);
        }
        void this.router.navigate(['..'], { relativeTo: this.route });
      });
  }
}
