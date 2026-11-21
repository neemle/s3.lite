import { ChangeDetectionStrategy, Component, effect, inject, input, output, signal } from '@angular/core';
import { I18n, TranslatePipe } from '../core/i18n';
import { S3Service } from '../core/s3.service';
import { ToastService } from '../core/toast.service';
import { Modal } from '../shared/modal';
import { AccessPanel } from './access-panel';
import { RulesPanel } from './rules-panel';

/** The settings of a bucket that its user may change: versions of files, automatic rules, and who can open the files. */
@Component({
  selector: 'app-bucket-settings-dialog',
  imports: [AccessPanel, Modal, RulesPanel, TranslatePipe],
  changeDetection: ChangeDetectionStrategy.OnPush,
  template: `
    <app-modal [wide]="true" [open]="open()" [title]="'browser.settings' | t" [description]="bucket()" (closed)="closed.emit()">
      <div class="tabs" role="tablist" style="margin-bottom: var(--s4)">
        <button type="button" role="tab" [attr.aria-selected]="tab() === 'general'" (click)="tab.set('general')">{{ 'bs.tab.general' | t }}</button>
        <button type="button" role="tab" [attr.aria-selected]="tab() === 'rules'" (click)="tab.set('rules')">{{ 'bs.tab.rules' | t }}</button>
        <button type="button" role="tab" [attr.aria-selected]="tab() === 'access'" (click)="tab.set('access')">{{ 'bs.tab.access' | t }}</button>
      </div>
      @if (tab() === 'general') {
        <label class="switch">
          <input type="checkbox" [checked]="enabled()" [disabled]="busy() || !loaded()" (change)="toggle($event)" />
          <span>
            <strong>{{ 'files.versioning' | t }}</strong><br />
            <span class="muted">{{ 'browser.versioningOn' | t }}</span>
          </span>
        </label>
      }
      @if (open()) {
        <app-rules-panel [hidden]="tab() !== 'rules'" [bucket]="bucket()" [active]="tab() === 'rules'" />
        <app-access-panel [hidden]="tab() !== 'access'" [bucket]="bucket()" [active]="tab() === 'access'" />
      }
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

  protected readonly tab = signal<'general' | 'rules' | 'access'>('general');
  protected readonly enabled = signal(false);
  protected readonly loaded = signal(false);
  protected readonly busy = signal(false);
  private readonly s3 = inject(S3Service);
  private readonly toasts = inject(ToastService);
  private readonly i18n = inject(I18n);

  constructor() {
    effect(() => {
      if (this.open()) {
        this.tab.set('general');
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
