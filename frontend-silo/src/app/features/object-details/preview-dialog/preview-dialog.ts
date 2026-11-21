// This file is part of MinIO Console Server
// Copyright (c) 2023 MinIO, Inc.
//
// This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later version.
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the implied warranty
// of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU Affero General Public License for more details.
// You should have received a copy of the GNU Affero General Public License along with this program. If not, see
// <http://www.gnu.org/licenses/>.
//
// Modified (AGPL-3.0 section 5(a)): ported from React to Angular and adapted to the s3.lite server by the s3.lite authors,
// last changed 2026-11-21.
// SPDX-License-Identifier: AGPL-3.0-or-later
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
