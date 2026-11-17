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
import { MatSlideToggle } from '@angular/material/slide-toggle';
import { Configuration } from '../../../api/models/configuration';
import { ConfigurationKv } from '../../../api/models/configuration-kv';
import { NotificationService } from '../../../core/layout/notification.service';
import { SettingsApi } from '../data/settings-api';
import { configValue } from '../data/webhook-rows';

export interface WebhookDialogData {
  /** Subsystem id (`logger_webhook` or `audit_webhook`). */
  readonly type: string;
  readonly label: string;
  /** The target being edited; null creates a new named target. */
  readonly existing: Configuration | null;
  readonly canWrite: boolean;
}

const NAME_PATTERN = /^(?=.*[a-zA-Z0-9]).+$/;
const ENDPOINT_PATTERN =
  /^https?:\/\/[a-zA-Z0-9\-.]+(:[0-9]+)?(\/[a-zA-Z0-9\-./]*)?$/;

/** Add or edit one webhook target; read-only when a value comes from an environment variable. */
@Component({
  selector: 'app-settings-webhook-dialog',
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
    MatSlideToggle,
  ],
  templateUrl: './webhook-dialog.html',
  styleUrl: './webhook-dialog.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class WebhookDialog {
  protected readonly data = inject<WebhookDialogData>(MAT_DIALOG_DATA);
  private readonly ref = inject(MatDialogRef<WebhookDialog, boolean>);
  private readonly api = inject(SettingsApi);
  private readonly notify = inject(NotificationService);

  protected readonly isNew = this.data.existing === null;
  protected readonly viewOnly =
    !this.data.canWrite ||
    (this.data.existing?.key_values ?? []).some((kv) => !!kv.env_override);
  protected readonly name = signal(this.data.existing?.name ?? '');
  protected readonly endpoint = signal(this.read('endpoint'));
  protected readonly token = signal(this.read('auth_token'));
  protected readonly enabled = signal(this.read('enable') !== 'off');
  protected readonly saving = signal(false);
  protected readonly nameValid = computed(
    () => !this.isNew || NAME_PATTERN.test(this.name()),
  );
  protected readonly endpointValid = computed(() =>
    ENDPOINT_PATTERN.test(this.endpoint()),
  );
  protected readonly title = computed(() => this.buildTitle());

  private read(key: string): string {
    return configValue(this.data.existing, key);
  }

  private buildTitle(): string {
    if (this.isNew) {
      return `New ${this.data.label}`;
    }
    return `${this.viewOnly ? 'View' : 'Edit'} ${this.data.label} - ${this.name()}`;
  }

  private payload(): ConfigurationKv[] {
    const base: ConfigurationKv[] = [
      { key: 'endpoint', value: this.endpoint() },
      { key: 'auth_token', value: this.token() },
    ];
    return this.isNew
      ? base
      : [...base, { key: 'enable', value: this.enabled() ? 'on' : 'off' }];
  }

  protected async save(): Promise<void> {
    if (this.viewOnly || !this.nameValid() || !this.endpointValid()) {
      return;
    }
    this.saving.set(true);
    try {
      const restart = await this.send();
      if (!restart) {
        this.notify.info('Configuration saved successfully');
      }
      this.ref.close(true);
    } catch (failure) {
      this.notify.error(failure);
      this.saving.set(false);
    }
  }

  private send(): Promise<boolean> {
    return this.isNew
      ? this.api.save(this.data.type, this.payload(), this.name().trim())
      : this.api.save(this.name(), this.payload());
  }
}
