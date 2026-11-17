import { Directive, input, output, signal } from '@angular/core';
import { entriesFromDrop, itemsFromEntries } from '../data/drop-entries';
import { UploadItem } from '../data/transfer-store';

/** Drag and drop target that collects dropped files and whole folders. */
@Directive({
  selector: '[appFileDropZone]',
  host: {
    '[class.drop-active]': 'active()',
    '(dragover)': 'onDragOver($event)',
    '(dragleave)': 'onDragLeave($event)',
    '(drop)': 'onDrop($event)',
  },
})
export class FileDropZone {
  readonly dropDisabled = input(false, { alias: 'appFileDropZoneDisabled' });
  readonly filesDropped = output<UploadItem[]>();
  protected readonly active = signal(false);

  protected onDragOver(event: DragEvent): void {
    if (this.dropDisabled() || !event.dataTransfer?.types.includes('Files')) {
      return;
    }
    event.preventDefault();
    this.active.set(true);
  }

  protected onDragLeave(event: DragEvent): void {
    const host = event.currentTarget as HTMLElement;
    if (!host.contains(event.relatedTarget as Node | null)) {
      this.active.set(false);
    }
  }

  protected onDrop(event: DragEvent): void {
    this.active.set(false);
    if (this.dropDisabled() || !event.dataTransfer) {
      return;
    }
    event.preventDefault();
    const entries = entriesFromDrop(event.dataTransfer);
    void itemsFromEntries(entries).then((items) => {
      if (items.length > 0) {
        this.filesDropped.emit(items);
      }
    });
  }
}
