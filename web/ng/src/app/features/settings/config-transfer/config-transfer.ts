import {
  ChangeDetectionStrategy,
  Component,
  inject,
  output,
  signal,
} from '@angular/core';
import { MatButton } from '@angular/material/button';
import { MatIcon } from '@angular/material/icon';
import { MatTooltip } from '@angular/material/tooltip';
import { NotificationService } from '../../../core/layout/notification.service';
import { ConfigTransferService } from '../data/config-transfer.service';
import { injectCanConfigure } from '../data/settings-access';

/** Export / Import buttons of the whole server configuration. */
@Component({
  selector: 'app-settings-config-transfer',
  imports: [MatButton, MatIcon, MatTooltip],
  templateUrl: './config-transfer.html',
  styleUrl: './config-transfer.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class ConfigTransfer {
  /** Emitted after a successful import so the open section reloads. */
  readonly imported = output<void>();

  private readonly transfer = inject(ConfigTransferService);
  private readonly notify = inject(NotificationService);
  protected readonly canConfigure = injectCanConfigure();
  protected readonly busy = signal(false);

  protected async export(): Promise<void> {
    await this.run(() => this.transfer.exportToFile());
  }

  protected async import(input: HTMLInputElement): Promise<void> {
    const file = input.files?.item(0);
    input.value = '';
    if (!file) {
      return;
    }
    const done = await this.run(() => this.transfer.importFile(file));
    if (done) {
      this.notify.info(
        'Configuration imported. Restart the server to apply it.',
      );
      this.imported.emit();
    }
  }

  private async run(action: () => Promise<void>): Promise<boolean> {
    this.busy.set(true);
    try {
      await action();
      return true;
    } catch (failure) {
      this.notify.error(failure);
      return false;
    } finally {
      this.busy.set(false);
    }
  }
}
