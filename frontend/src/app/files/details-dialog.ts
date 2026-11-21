import { ChangeDetectionStrategy, Component, DestroyRef, effect, inject, input, output, signal } from '@angular/core';
import { I18n, TranslatePipe } from '../core/i18n';
import { ObjectHead, S3Service, baseName } from '../core/s3.service';
import { ToastService } from '../core/toast.service';
import { Modal } from '../shared/modal';
import { isImage, isText } from './file-kind';

/** What the details window shows of a file in the way of a preview: an image, the first part of a text, or nothing. */
type Preview = { kind: 'image'; url: string } | { kind: 'text'; text: string } | { kind: 'too-big' } | { kind: 'none' } | null;

const IMAGE_LIMIT = 10 * 1024 * 1024;
const TEXT_LIMIT = 256 * 1024;

/** What the server knows about a file: its size, type, checksum, version and custom information, and a preview. */
@Component({
  selector: 'app-details-dialog',
  imports: [Modal, TranslatePipe],
  changeDetection: ChangeDetectionStrategy.OnPush,
  styles: `
    dl { display: grid; grid-template-columns: max-content minmax(0, 1fr); gap: var(--s2) var(--s4); margin: 0; }
    dt { color: var(--text-2); }
    dd { margin: 0; overflow-wrap: anywhere; }
    img { display: block; max-width: 100%; max-height: 18rem; margin: 0 auto; border-radius: var(--r-sm); background: var(--surface-2); }
    pre { margin: 0; max-height: 14rem; overflow: auto; padding: var(--s3); border-radius: var(--r-sm); background: var(--surface-2); font: 400 var(--fs-sm) / 1.5 var(--mono); white-space: pre-wrap; overflow-wrap: anywhere; }
    h3 { margin: var(--s4) 0 var(--s2); }
  `,
  template: `
    <app-modal [open]="key() !== null" [title]="title()" [wide]="true" (closed)="closed.emit()">
      @if (head(); as info) {
        <dl>
          <dt>{{ 'common.size' | t }}</dt><dd class="num">{{ i18n.bytes(info.size) }}</dd>
          <dt>{{ 'common.modified' | t }}</dt><dd>{{ i18n.date(info.modified, 'long') }}</dd>
          <dt>{{ 'details.type' | t }}</dt><dd class="mono">{{ info.contentType || '–' }}</dd>
          <dt>{{ 'details.etag' | t }}</dt><dd class="mono">{{ info.etag || '–' }}</dd>
          <dt>{{ 'details.storageClass' | t }}</dt><dd>{{ info.storageClass }}</dd>
          @if (info.versionId) {
            <dt>{{ 'details.version' | t }}</dt><dd class="mono">{{ info.versionId }}</dd>
          }
        </dl>
        <h3>{{ 'details.metadata' | t }}</h3>
        @if (entries().length === 0) {
          <p class="muted">{{ 'details.noMetadata' | t }}</p>
        } @else {
          <dl>
            @for (entry of entries(); track entry[0]) {
              <dt class="mono">{{ entry[0] }}</dt><dd>{{ entry[1] }}</dd>
            }
          </dl>
        }
        <h3>{{ 'details.preview' | t }}</h3>
        @switch (preview()?.kind) {
          @case ('image') {
            <img [src]="imageUrl()" [alt]="title()" />
          }
          @case ('text') {
            <pre>{{ text() }}</pre>
          }
          @case ('too-big') {
            <p class="muted">{{ 'details.previewTooBig' | t }}</p>
          }
          @case ('none') {
            <p class="muted">{{ 'details.previewNone' | t }}</p>
          }
          @default {
            <p class="muted"><span class="spinner"></span> {{ 'common.loading' | t }}</p>
          }
        }
      } @else if (key() !== null) {
        <p class="muted"><span class="spinner"></span> {{ 'common.loading' | t }}</p>
      }
      <ng-container footer><button type="button" class="btn" (click)="closed.emit()">{{ 'common.close' | t }}</button></ng-container>
    </app-modal>
  `,
})
export class DetailsDialog {
  readonly key = input.required<string | null>();
  readonly bucket = input.required<string>();
  readonly closed = output<void>();

  protected readonly i18n = inject(I18n);
  protected readonly head = signal<ObjectHead | null>(null);
  protected readonly preview = signal<Preview>(null);
  private readonly s3 = inject(S3Service);
  private readonly toasts = inject(ToastService);
  private objectUrl = '';

  constructor() {
    inject(DestroyRef).onDestroy(() => this.revoke());
    effect(() => {
      const key = this.key();
      this.head.set(null);
      this.preview.set(null);
      this.revoke();
      if (key !== null) {
        void this.load(this.bucket(), key);
      }
    });
  }

  protected title(): string {
    const key = this.key();
    return key === null ? '' : baseName(key);
  }

  protected entries(): [string, string][] {
    return Object.entries(this.head()?.metadata ?? {}).sort((a, b) => a[0].localeCompare(b[0]));
  }

  protected imageUrl(): string {
    const preview = this.preview();
    return preview?.kind === 'image' ? preview.url : '';
  }

  protected text(): string {
    const preview = this.preview();
    return preview?.kind === 'text' ? preview.text : '';
  }

  private revoke(): void {
    if (this.objectUrl) {
      URL.revokeObjectURL(this.objectUrl);
      this.objectUrl = '';
    }
  }

  private async load(bucket: string, key: string): Promise<void> {
    try {
      const head = await this.s3.head(bucket, key);
      if (this.key() !== key) {
        return;
      }
      this.head.set(head);
      this.preview.set(await this.previewOf(bucket, key, head));
    } catch (error) {
      this.toasts.error(error);
    }
  }

  private async previewOf(bucket: string, key: string, head: ObjectHead): Promise<Preview> {
    const name = baseName(key);
    if (isImage(name) || head.contentType.startsWith('image/')) {
      if (head.size > IMAGE_LIMIT) {
        return { kind: 'too-big' };
      }
      const blob = await this.s3.read(bucket, key);
      this.objectUrl = URL.createObjectURL(blob);
      return { kind: 'image', url: this.objectUrl };
    }
    if (isText(name) || head.contentType.startsWith('text/')) {
      if (head.size > TEXT_LIMIT) {
        return { kind: 'too-big' };
      }
      return { kind: 'text', text: await (await this.s3.read(bucket, key)).text() };
    }
    return { kind: 'none' };
  }
}
