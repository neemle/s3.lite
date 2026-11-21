import { ChangeDetectionStrategy, Component, effect, inject, input, output, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { I18n, MessageKey, TranslatePipe } from '../core/i18n';
import { S3Service } from '../core/s3.service';
import { ToastService } from '../core/toast.service';
import { Icon } from '../shared/icon';
import { Modal } from '../shared/modal';

interface Lifetime {
  seconds: number;
  label: MessageKey;
}

/** The lifetimes a link can have: the server allows up to seven days. */
export const LIFETIMES: Lifetime[] = [
  { seconds: 15 * 60, label: 'share.15m' },
  { seconds: 3600, label: 'share.1h' },
  { seconds: 86400, label: 'share.1d' },
  { seconds: 7 * 86400, label: 'share.7d' },
];

/** A link to a file for people who do not have an account: it works for the time the user picks. */
@Component({
  selector: 'app-share-dialog',
  imports: [FormsModule, Icon, Modal, TranslatePipe],
  changeDetection: ChangeDetectionStrategy.OnPush,
  template: `
    <app-modal [open]="key() !== null" [title]="'share.title' | t: { name: name() }" (closed)="closed.emit()">
      <div class="stack">
        <div class="field">
          <label for="share-lifetime">{{ 'share.expires' | t }}</label>
          <select id="share-lifetime" class="select" [ngModel]="seconds()" (ngModelChange)="seconds.set(+$event)">
            @for (lifetime of lifetimes; track lifetime.seconds) {
              <option [ngValue]="lifetime.seconds">{{ lifetime.label | t }}</option>
            }
          </select>
        </div>
        <div class="field">
          <label for="share-link">{{ 'share.copy' | t }}</label>
          <div class="input-group">
            <input id="share-link" class="input mono" readonly [value]="link()" (focus)="select($event)" />
            <button type="button" class="btn primary" [disabled]="!link()" (click)="copy()"><app-icon name="copy" [size]="16" />{{ 'common.copy' | t }}</button>
          </div>
        </div>
        <p class="alert"><app-icon name="info" [size]="18" /><span>{{ 'share.note' | t }}</span></p>
      </div>
      <ng-container footer><button type="button" class="btn" (click)="closed.emit()">{{ 'common.close' | t }}</button></ng-container>
    </app-modal>
  `,
})
export class ShareDialog {
  /** The key of the file to share; null keeps the window closed. */
  readonly key = input.required<string | null>();
  readonly bucket = input.required<string>();
  readonly name = input('');
  readonly closed = output<void>();

  protected readonly lifetimes = LIFETIMES;
  protected readonly seconds = signal(LIFETIMES[1].seconds);
  protected readonly link = signal('');
  private readonly s3 = inject(S3Service);
  private readonly toasts = inject(ToastService);
  private readonly i18n = inject(I18n);

  constructor() {
    // A new link for the file and the lifetime that are chosen.
    effect(() => {
      const key = this.key();
      const seconds = this.seconds();
      this.link.set('');
      if (key !== null) {
        this.s3.link(this.bucket(), key, seconds).then((link) => this.link.set(link), (error) => this.toasts.error(error));
      }
    });
  }

  protected select(event: Event): void {
    (event.target as HTMLInputElement).select();
  }

  protected async copy(): Promise<void> {
    try {
      await navigator.clipboard.writeText(this.link());
      this.toasts.success(this.i18n.t('share.copied'));
    } catch {
      // The browser may refuse: the link is selected, so the user can copy it by hand.
      (document.getElementById('share-link') as HTMLInputElement | null)?.select();
    }
  }
}
