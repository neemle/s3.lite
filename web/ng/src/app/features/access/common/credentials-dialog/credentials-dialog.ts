import { ChangeDetectionStrategy, Component, inject } from '@angular/core';
import { MatButton, MatIconButton } from '@angular/material/button';
import {
  MAT_DIALOG_DATA,
  MatDialogActions,
  MatDialogClose,
  MatDialogContent,
  MatDialogTitle,
} from '@angular/material/dialog';
import { MatIcon } from '@angular/material/icon';
import { MatTooltip } from '@angular/material/tooltip';
import { NotificationService } from '../../../../core/layout/notification.service';
import { saveTextFile } from '../../../../shared/file-save';

/** Credentials of a freshly created access key; the secret is shown only in this dialog. */
export interface NewCredentials {
  readonly entity: string;
  readonly accessKey: string;
  readonly secretKey: string;
  readonly url: string;
}

interface CredentialRow {
  readonly label: string;
  readonly value: string;
}

/** One-time display of new credentials with copy and download (mc import format). */
@Component({
  selector: 'app-access-credentials-dialog',
  imports: [
    MatButton,
    MatDialogActions,
    MatDialogClose,
    MatDialogContent,
    MatDialogTitle,
    MatIcon,
    MatIconButton,
    MatTooltip,
  ],
  templateUrl: './credentials-dialog.html',
  styleUrl: './credentials-dialog.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class CredentialsDialog {
  protected readonly data = inject<NewCredentials>(MAT_DIALOG_DATA);
  private readonly notify = inject(NotificationService);

  protected readonly rows: readonly CredentialRow[] = [
    { label: 'Access Key', value: this.data.accessKey },
    { label: 'Secret Key', value: this.data.secretKey },
  ];

  protected async copy(row: CredentialRow): Promise<void> {
    try {
      await navigator.clipboard.writeText(row.value);
      this.notify.info(`${row.label} copied to the clipboard`);
    } catch (failure) {
      this.notify.error(failure);
    }
  }

  /** Downloads the credentials in the format `mc alias import` understands. */
  protected download(): void {
    const credentials = {
      url: this.data.url || window.location.origin,
      accessKey: this.data.accessKey,
      secretKey: this.data.secretKey,
      api: 's3v4',
      path: 'auto',
    };
    saveTextFile('credentials.json', JSON.stringify(credentials));
  }
}
