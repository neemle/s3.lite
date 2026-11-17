import {
  ChangeDetectionStrategy,
  Component,
  computed,
  inject,
  signal,
} from '@angular/core';
import { FormsModule } from '@angular/forms';
import { MatButton } from '@angular/material/button';
import {
  MAT_DIALOG_DATA,
  MatDialogActions,
  MatDialogClose,
  MatDialogContent,
  MatDialogRef,
  MatDialogTitle,
} from '@angular/material/dialog';
import { MatFormField, MatHint, MatLabel } from '@angular/material/form-field';
import { MatInput } from '@angular/material/input';
import { NotificationService } from '../../../../core/layout/notification.service';

export const MIN_PASSWORD_LENGTH = 8;

export interface ChangePasswordData {
  readonly user: string;
  readonly save: (secretKey: string) => Promise<void>;
}

/** Sets a new secret key for a user. */
@Component({
  selector: 'app-user-change-password-dialog',
  imports: [
    FormsModule,
    MatButton,
    MatDialogActions,
    MatDialogClose,
    MatDialogContent,
    MatDialogTitle,
    MatFormField,
    MatHint,
    MatInput,
    MatLabel,
  ],
  templateUrl: './change-password-dialog.html',
  styleUrl: './change-password-dialog.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class ChangePasswordDialog {
  protected readonly data = inject<ChangePasswordData>(MAT_DIALOG_DATA);
  private readonly ref = inject(MatDialogRef<ChangePasswordDialog, boolean>);
  private readonly notify = inject(NotificationService);

  protected readonly password = signal('');
  protected readonly again = signal('');
  protected readonly saving = signal(false);
  protected readonly valid = computed(
    () =>
      this.password().length >= MIN_PASSWORD_LENGTH &&
      this.password() === this.again(),
  );

  protected async save(): Promise<void> {
    if (!this.valid() || this.saving()) {
      return;
    }
    this.saving.set(true);
    try {
      await this.data.save(this.password());
      this.ref.close(true);
    } catch (failure) {
      this.notify.error(failure);
      this.saving.set(false);
    }
  }
}
