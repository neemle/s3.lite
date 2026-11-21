import { ChangeDetectionStrategy, Component, effect, inject, input, signal } from '@angular/core';
import { DialogService } from '../core/dialog.service';
import { I18n, TranslatePipe } from '../core/i18n';
import { S3Service } from '../core/s3.service';
import { ToastService } from '../core/toast.service';
import { accessOf, publicReadPolicy } from './lifecycle';

type Access = 'private' | 'public' | 'custom';

/** Who can open the files of a bucket: only people with access, or anyone with the link (read only). */
@Component({
  selector: 'app-access-panel',
  imports: [TranslatePipe],
  changeDetection: ChangeDetectionStrategy.OnPush,
  styles: `
    :host { display: grid; gap: var(--s3); }
    .choices { display: grid; gap: var(--s2); }
    label.choice { display: grid; grid-template-columns: auto 1fr; gap: 0 var(--s3); padding: var(--s3); border: 1px solid var(--line); border-radius: var(--r-sm); cursor: pointer; }
    label.choice:has(input:checked) { border-color: var(--accent); background: var(--accent-soft); }
    label.choice .desc { grid-column: 2; color: var(--text-2); font-size: var(--fs-sm); }
    .custom { display: grid; gap: var(--s2); padding: var(--s3); border: 1px solid var(--warn); border-radius: var(--r-sm); background: var(--warn-soft); }
  `,
  template: `
    <h3>{{ 'ac.title' | t }}</h3>
    @if (loading()) {
      <p class="muted"><span class="spinner"></span> {{ 'common.loading' | t }}</p>
    } @else {
      <div class="choices" role="radiogroup" [attr.aria-label]="'ac.title' | t">
        <label class="choice">
          <input type="radio" name="access" [checked]="access() === 'private'" [disabled]="busy() || access() === 'custom'" (change)="makePrivate()" />
          <strong>{{ 'ac.private' | t }}</strong>
          <span class="desc">{{ 'ac.private.desc' | t }}</span>
        </label>
        <label class="choice">
          <input type="radio" name="access" [checked]="access() === 'public'" [disabled]="busy() || access() === 'custom'" (change)="makePublic()" />
          <strong>{{ 'ac.public' | t }}</strong>
          <span class="desc">{{ 'ac.public.desc' | t }}</span>
        </label>
      </div>
      @if (access() === 'custom') {
        <div class="custom">
          <strong>{{ 'ac.custom' | t }}</strong>
          <span>{{ 'ac.custom.desc' | t }}</span>
          <div><button type="button" class="btn" (click)="removeCustom()" [disabled]="busy()">{{ 'ac.removeCustom' | t }}</button></div>
        </div>
      }
    }
  `,
})
export class AccessPanel {
  readonly bucket = input.required<string>();
  readonly active = input(true);

  private readonly s3 = inject(S3Service);
  private readonly toasts = inject(ToastService);
  private readonly dialogs = inject(DialogService);
  private readonly i18n = inject(I18n);

  protected readonly access = signal<Access>('private');
  protected readonly loading = signal(true);
  protected readonly busy = signal(false);
  private loaded = '';

  constructor() {
    effect(() => {
      const bucket = this.bucket();
      if (this.active() && this.loaded !== bucket) {
        this.loaded = bucket;
        void this.load(bucket);
      }
    });
  }

  private async load(bucket: string): Promise<void> {
    this.loading.set(true);
    try {
      this.access.set(accessOf(bucket, await this.s3.bucketPolicy(bucket)));
    } catch (error) {
      this.toasts.error(error);
    } finally {
      this.loading.set(false);
    }
  }

  protected async makePublic(): Promise<void> {
    const bucket = this.bucket();
    const confirmed = await this.dialogs.confirm({
      title: this.i18n.t('ac.public.confirm.title', { name: bucket }),
      message: this.i18n.t('ac.public.confirm.body'),
      confirm: this.i18n.t('ac.public.confirm.yes'),
      cancel: this.i18n.t('common.cancel'),
      danger: true,
    });
    if (!confirmed) {
      // The choice goes back to what it was.
      this.access.set(this.access() === 'public' ? 'public' : 'private');
      await this.reload();
      return;
    }
    await this.change(() => this.s3.setBucketPolicy(bucket, publicReadPolicy(bucket)), 'public');
  }

  protected makePrivate(): Promise<void> {
    return this.change(() => this.s3.deleteBucketPolicy(this.bucket()), 'private');
  }

  protected async removeCustom(): Promise<void> {
    const confirmed = await this.dialogs.confirm({
      title: this.i18n.t('ac.removeCustom.title', { name: this.bucket() }),
      message: this.i18n.t('ac.removeCustom.body'),
      confirm: this.i18n.t('ac.removeCustom'),
      cancel: this.i18n.t('common.cancel'),
      danger: true,
    });
    if (confirmed) {
      await this.change(() => this.s3.deleteBucketPolicy(this.bucket()), 'private');
    }
  }

  private async reload(): Promise<void> {
    this.loaded = '';
    await this.load(this.bucket());
  }

  private async change(action: () => Promise<void>, result: Access): Promise<void> {
    this.busy.set(true);
    try {
      await action();
      this.access.set(result);
      this.toasts.success(this.i18n.t('ac.saved'));
    } catch (error) {
      this.toasts.error(error);
      await this.reload();
    } finally {
      this.busy.set(false);
    }
  }
}
