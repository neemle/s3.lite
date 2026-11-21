import { ChangeDetectionStrategy, Component, effect, inject, input, output, signal } from '@angular/core';
import { I18n, TranslatePipe } from '../core/i18n';
import { S3Service } from '../core/s3.service';
import { ToastService } from '../core/toast.service';
import { Modal } from '../shared/modal';

/** The settings of a bucket that its user may change: whether it keeps every version of a file. */
@Component({
  selector: 'app-bucket-settings-dialog',
  imports: [Modal, TranslatePipe],
  changeDetection: ChangeDetectionStrategy.OnPush,
  template: `
    <app-modal [open]="open()" [title]="'browser.settings' | t" [description]="bucket()" (closed)="closed.emit()">
      <label class="switch">
        <input type="checkbox" [checked]="enabled()" [disabled]="busy() || !loaded()" (change)="toggle($event)" />
        <span>
          <strong>{{ 'files.versioning' | t }}</strong><br />
          <span class="muted">{{ 'browser.versioningOn' | t }}</span>
        </span>
      </label>
      <ng-container footer><button type="button" class="btn" (click)="closed.emit()">{{ 'common.close' | t }}</button></ng-container>
    </app-modal>
  `,
})
export class BucketSettingsDialog {
  readonly open = input.required<boolean>();
  readonly bucket = input.required<string>();
  readonly closed = output<void>();
  /** The setting changed: the page that shows the bucket may refresh. */
  readonly changed = output<void>();

  protected readonly enabled = signal(false);
  protected readonly loaded = signal(false);
  protected readonly busy = signal(false);
  private readonly s3 = inject(S3Service);
  private readonly toasts = inject(ToastService);
  private readonly i18n = inject(I18n);

  constructor() {
    effect(() => {
      if (this.open()) {
        this.loaded.set(false);
        this.s3.versioning(this.bucket()).then(
          (status) => {
            this.enabled.set(status === 'Enabled');
            this.loaded.set(true);
          },
          (error) => this.toasts.error(error),
        );
      }
    });
  }

  protected async toggle(event: Event): Promise<void> {
    const wanted = (event.target as HTMLInputElement).checked;
    this.busy.set(true);
    try {
      await this.s3.setVersioning(this.bucket(), wanted);
      this.enabled.set(wanted);
      this.toasts.success(this.i18n.t(wanted ? 'files.versioning' : 'common.disabled'));
      this.changed.emit();
    } catch (error) {
      (event.target as HTMLInputElement).checked = !wanted;
      this.toasts.error(error);
    } finally {
      this.busy.set(false);
    }
  }
}
