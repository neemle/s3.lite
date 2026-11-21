import { ChangeDetectionStrategy, Component, computed, inject, signal } from '@angular/core';
import { I18n, TranslatePipe } from '../core/i18n';
import { Icon } from '../shared/icon';
import { MAX_SINGLE_UPLOAD, UploadItem, UploadQueue } from './upload-queue.service';

/** The panel in the corner that shows the files on their way to the server, with the progress of each one. */
@Component({
  selector: 'app-upload-queue-panel',
  imports: [Icon, TranslatePipe],
  changeDetection: ChangeDetectionStrategy.OnPush,
  styles: `
    :host { display: contents; }
    section { position: fixed; right: var(--s4); bottom: var(--s4); z-index: 70; width: min(24rem, calc(100vw - 2rem)); max-height: 60dvh; display: flex; flex-direction: column; background: var(--surface); border: 1px solid var(--line); border-radius: var(--r-md); box-shadow: var(--shadow); overflow: hidden; }
    header { display: flex; align-items: center; gap: var(--s2); padding: var(--s2) var(--s3) var(--s2) var(--s4); border-bottom: 1px solid var(--line); background: var(--surface-2); }
    header strong { flex: 1; font-weight: 600; }
    ul { margin: 0; padding: 0; list-style: none; overflow-y: auto; }
    li { display: grid; gap: var(--s1); padding: var(--s3) var(--s4); border-bottom: 1px solid var(--line); }
    li:last-child { border-bottom: 0; }
    .line { display: flex; align-items: center; gap: var(--s2); min-width: 0; }
    .name { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-weight: 500; }
    .meta { color: var(--text-2); font-size: var(--fs-sm); display: flex; justify-content: space-between; gap: var(--s2); }
  `,
  template: `
    @if (items().length > 0) {
      <section [attr.aria-label]="'queue.title' | t">
        <header>
          <strong>{{ 'queue.title' | t }} <span class="muted">· {{ 'queue.summary' | t: { count: items().length } }}</span></strong>
          <button type="button" class="btn ghost sm" (click)="queue.clearFinished()">{{ 'queue.clear' | t }}</button>
          <button type="button" class="btn ghost icon sm" [attr.aria-label]="open() ? ('common.close' | t) : ('queue.title' | t)" [attr.aria-expanded]="open()" (click)="open.set(!open())">
            <app-icon [name]="open() ? 'chevron-down' : 'chevron-up'" [size]="16" />
          </button>
        </header>
        @if (open()) {
          <ul>
            @for (item of items(); track item.id) {
              <li>
                <div class="line">
                  <app-icon [name]="icon(item)" [size]="16" [class]="item.state === 'done' ? 'ok' : item.state === 'failed' ? 'bad' : 'muted'" />
                  <span class="name" [title]="item.key">{{ item.name }}</span>
                  @if (item.state === 'uploading' || item.state === 'waiting') {
                    <button type="button" class="btn ghost icon sm" [attr.aria-label]="'queue.cancel' | t" (click)="queue.cancel(item.id)"><app-icon name="x" [size]="14" /></button>
                  } @else if (item.state === 'failed' || item.state === 'canceled') {
                    <button type="button" class="btn ghost sm" (click)="queue.retry(item.id)">{{ 'queue.retry' | t }}</button>
                  }
                </div>
                @if (item.state === 'uploading') {
                  <div class="progress" role="progressbar" [attr.aria-valuenow]="percent(item)" aria-valuemin="0" aria-valuemax="100"><span [style.width.%]="percent(item)"></span></div>
                }
                <div class="meta">
                  <span [class.bad]="item.state === 'failed'">{{ status(item) }}</span>
                  <span class="num">{{ i18n.bytes(item.size) }}</span>
                </div>
              </li>
            }
          </ul>
        }
      </section>
    }
  `,
})
export class UploadQueuePanel {
  protected readonly queue = inject(UploadQueue);
  protected readonly i18n = inject(I18n);
  protected readonly items = this.queue.items;
  protected readonly open = signal(true);
  protected readonly count = computed(() => this.items().length);

  protected percent(item: UploadItem): number {
    return item.size > 0 ? Math.min(100, Math.round((item.loaded / item.size) * 100)) : 0;
  }

  protected icon(item: UploadItem): 'check-circle' | 'alert' | 'x-circle' | 'upload' | 'clock' {
    return item.state === 'done' ? 'check-circle' : item.state === 'failed' ? 'alert' : item.state === 'canceled' ? 'x-circle' : item.state === 'uploading' ? 'upload' : 'clock';
  }

  protected status(item: UploadItem): string {
    switch (item.state) {
      case 'done':
        return this.i18n.t('queue.done');
      case 'canceled':
        return this.i18n.t('queue.canceled');
      case 'waiting':
        return this.i18n.t('queue.waiting');
      case 'failed':
        return item.error === 'too-big' ? this.i18n.t('queue.tooBig', { size: this.i18n.bytes(MAX_SINGLE_UPLOAD) }) : item.error || this.i18n.t('queue.failed');
      default:
        return `${this.percent(item)}%`;
    }
  }
}
