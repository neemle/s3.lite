import { Injectable, inject, signal } from '@angular/core';
import { ServiceService } from '../../api/services/service.service';
import { NotificationService } from './notification.service';

/** Tracks whether a configuration change requires a server restart (banner in the shell). */
@Injectable({ providedIn: 'root' })
export class ServerRestart {
  private readonly service = inject(ServiceService);
  private readonly notify = inject(NotificationService);
  private readonly neededState = signal(false);
  private readonly busyState = signal(false);

  readonly needed = this.neededState.asReadonly();
  readonly busy = this.busyState.asReadonly();

  markNeeded(): void {
    this.neededState.set(true);
  }

  async restart(): Promise<void> {
    this.busyState.set(true);
    try {
      await this.service.restartService();
      this.neededState.set(false);
    } catch (error) {
      this.notify.error(error);
    } finally {
      this.busyState.set(false);
    }
  }
}
