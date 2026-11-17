import {
  ChangeDetectionStrategy,
  Component,
  DestroyRef,
  inject,
  signal,
} from '@angular/core';
import { MatButton } from '@angular/material/button';
import { MAT_DIALOG_DATA, MatDialogModule } from '@angular/material/dialog';
import { MatProgressBar } from '@angular/material/progress-bar';
import { DomSanitizer, SafeResourceUrl } from '@angular/platform-browser';
import { ObjectMutations } from '../data/object-mutations';
import { previewKind } from '../logic/preview-kind';
import { targetRef } from '../logic/target-ref';
import { ObjectTarget, PreviewKind } from '../object-details.types';

export interface PreviewDialogData extends ObjectTarget {
  /** Content type from the object metadata, used when the file name says nothing. */
  readonly contentType?: string;
}

/** Text previews stop here so a huge log file cannot freeze the tab. */
const MAX_TEXT_BYTES = 512 * 1024;

type PreviewState = 'loading' | 'ready' | 'unavailable' | 'failed';

/** Inline preview of an image, PDF, audio, video or text object (React: PreviewFileModal). */
@Component({
  selector: 'app-preview-dialog',
  imports: [MatDialogModule, MatButton, MatProgressBar],
  templateUrl: './preview-dialog.html',
  styleUrl: './preview-dialog.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class PreviewDialog {
  private readonly data = inject<PreviewDialogData>(MAT_DIALOG_DATA);
  private readonly mutations = inject(ObjectMutations);
  private readonly sanitizer = inject(DomSanitizer);
  private objectUrl = '';

  protected readonly name = this.data.object.name ?? '';
  protected readonly kind: PreviewKind = previewKind(
    this.name,
    this.data.contentType,
  );
  protected readonly state = signal<PreviewState>('loading');
  protected readonly url = signal('');
  protected readonly frameUrl = signal<SafeResourceUrl | null>(null);
  protected readonly text = signal('');

  constructor() {
    inject(DestroyRef).onDestroy(() => this.release());
    void this.load();
  }

  private async load(): Promise<void> {
    if (this.kind === 'none') {
      this.state.set('unavailable');
      return;
    }
    const blob = await this.mutations.fetchContent(targetRef(this.data));
    if (!blob) {
      this.state.set('failed');
      return;
    }
    await this.show(blob);
    this.state.set('ready');
  }

  private async show(blob: Blob): Promise<void> {
    if (this.kind === 'text') {
      this.text.set(await blob.slice(0, MAX_TEXT_BYTES).text());
      return;
    }
    this.objectUrl = URL.createObjectURL(blob);
    this.url.set(this.objectUrl);
    if (this.kind === 'pdf') {
      this.frameUrl.set(
        this.sanitizer.bypassSecurityTrustResourceUrl(this.objectUrl),
      );
    }
  }

  private release(): void {
    if (this.objectUrl) {
      URL.revokeObjectURL(this.objectUrl);
    }
  }
}
