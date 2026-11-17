import {
  ChangeDetectionStrategy,
  Component,
  inject,
  signal,
} from '@angular/core';
import { MatButton } from '@angular/material/button';
import {
  MAT_DIALOG_DATA,
  MatDialogActions,
  MatDialogClose,
  MatDialogContent,
  MatDialogRef,
  MatDialogTitle,
} from '@angular/material/dialog';
import { toApiFailure } from '../../../core/http/api-failure';
import { ErrorBanner } from '../../../shared/error-banner/error-banner';

export interface BucketDeleteDialogData {
  readonly name: string;
  /** Performs the deletion; the dialog stays open and shows the failure when it rejects. */
  readonly action: () => Promise<void>;
}

/** Confirmation before a bucket is deleted. Closes with `true` once the deletion succeeded. */
@Component({
  selector: 'app-bucket-delete-dialog',
  imports: [
    ErrorBanner,
    MatButton,
    MatDialogActions,
    MatDialogClose,
    MatDialogContent,
    MatDialogTitle,
  ],
  templateUrl: './bucket-delete-dialog.html',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class BucketDeleteDialog {
  protected readonly data = inject<BucketDeleteDialogData>(MAT_DIALOG_DATA);
  private readonly ref =
    inject<MatDialogRef<BucketDeleteDialog, boolean>>(MatDialogRef);

  protected readonly busy = signal(false);
  protected readonly error = signal<string | null>(null);

  protected async confirm(): Promise<void> {
    this.busy.set(true);
    this.error.set(null);
    try {
      await this.data.action();
      this.ref.close(true);
    } catch (error) {
      this.error.set(toApiFailure(error).message);
      this.busy.set(false);
    }
  }
}
