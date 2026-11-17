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
import { NotificationService } from '../../../core/layout/notification.service';
import { ErrorBanner } from '../../../shared/error-banner/error-banner';
import { LoadingState } from '../../../shared/loading-state/loading-state';
import { confirmAction } from '../../../shared/confirm-dialog/confirm-dialog-opener';
import { FieldEditor } from '../field-editor/field-editor';
import { injectCanConfigure } from '../data/settings-access';
import { SettingsEvents } from '../data/settings-events';
import { findSubsystem } from '../data/subsystems';
import { WebhookEndpoints } from '../webhook-endpoints/webhook-endpoints';
import { SubsystemFormStore } from './subsystem-form.store';

const RESTORE_MESSAGE =
  'Are you sure you want to restore these configurations to default values? ' +
  'Please note that this may cause your system to not be accessible.';

/** One settings tab: key/value form (or webhook endpoints) of the subsystem in the route. */
@Component({
  selector: 'app-settings-subsystem-form',
  imports: [
    ErrorBanner,
    FieldEditor,
    LoadingState,
    MatButton,
    WebhookEndpoints,
  ],
  providers: [SubsystemFormStore],
  templateUrl: './subsystem-form.html',
  styleUrl: './subsystem-form.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class SubsystemForm {
  /** Route parameter `:subsystem`. */
  readonly subsystem = input.required<string>();

  protected readonly store = inject(SubsystemFormStore);
  private readonly events = inject(SettingsEvents);
  private readonly dialog = inject(MatDialog);
  private readonly notify = inject(NotificationService);
  protected readonly canConfigure = injectCanConfigure();
  protected readonly def = computed(() => findSubsystem(this.subsystem()));

  constructor() {
    effect(() => {
      const id = this.subsystem();
      this.events.version();
      if (findSubsystem(id)) {
        untracked(() => void this.store.load(id));
      }
    });
  }

  protected async save(): Promise<void> {
    if (!this.store.canSave() || !this.canConfigure()) {
      return;
    }
    try {
      const restart = await this.store.save();
      if (!restart) {
        this.notify.info('Configuration saved successfully');
      }
    } catch (failure) {
      this.notify.error(failure);
    }
  }

  protected async restoreDefaults(): Promise<void> {
    const confirmed = await confirmAction(this.dialog, {
      title: 'Restore Defaults',
      message: RESTORE_MESSAGE,
      confirmText: 'Yes, Reset Configuration',
    });
    if (!confirmed) {
      return;
    }
    try {
      await this.store.restoreDefaults();
    } catch (failure) {
      this.notify.error(failure);
    }
  }

  protected reload(): void {
    void this.store.load(this.subsystem());
  }
}
