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
import { MatProgressBar } from '@angular/material/progress-bar';
import { NotificationService } from '../../../../core/layout/notification.service';

export interface ConfirmData {
  readonly title: string;
  readonly message: string;
  /** Names the action applies to, listed in bold. */
  readonly items?: readonly string[];
  readonly confirmText?: string;
  /** Runs when confirmed; the dialog closes with `true` once it resolves. */
  readonly action: () => Promise<void>;
}

/** Confirmation dialog that runs the action itself and reports failures as a toast. */
@Component({
  selector: 'app-identity-confirm',
  imports: [
    MatButton,
    MatDialogActions,
    MatDialogClose,
    MatDialogContent,
    MatDialogTitle,
    MatProgressBar,
  ],
  templateUrl: './confirm-dialog.html',
  styleUrl: './confirm-dialog.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class ConfirmDialog {
  protected readonly data = inject<ConfirmData>(MAT_DIALOG_DATA);
  private readonly ref = inject(MatDialogRef<ConfirmDialog, boolean>);
  private readonly notify = inject(NotificationService);
  protected readonly busy = signal(false);

  protected async confirm(): Promise<void> {
    this.busy.set(true);
    try {
      await this.data.action();
      this.ref.close(true);
    } catch (failure) {
      this.notify.error(failure);
      this.busy.set(false);
    }
  }
}
