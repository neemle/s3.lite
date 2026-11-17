import {
  ChangeDetectionStrategy,
  Component,
  input,
  output,
} from '@angular/core';
import { FormsModule } from '@angular/forms';
import { MatButton, MatIconButton } from '@angular/material/button';
import {
  MatFormField,
  MatLabel,
  MatPrefix,
} from '@angular/material/form-field';
import { MatIcon } from '@angular/material/icon';
import { MatInput } from '@angular/material/input';
import { MatMenu, MatMenuItem, MatMenuTrigger } from '@angular/material/menu';
import { MatSlideToggle } from '@angular/material/slide-toggle';
import { MatTooltip } from '@angular/material/tooltip';
import { itemsFromFileList } from '../data/drop-entries';
import { UploadItem } from '../data/transfer-store';

/** Search, listing toggles and the object actions (upload, folder, download, delete). */
@Component({
  selector: 'app-object-toolbar',
  imports: [
    FormsModule,
    MatButton,
    MatIconButton,
    MatFormField,
    MatLabel,
    MatPrefix,
    MatIcon,
    MatInput,
    MatMenu,
    MatMenuItem,
    MatMenuTrigger,
    MatSlideToggle,
    MatTooltip,
  ],
  templateUrl: './object-toolbar.html',
  styleUrl: './object-toolbar.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class ObjectToolbar {
  readonly search = input('');
  readonly versions = input(false);
  readonly showDeleted = input(false);
  readonly selectedCount = input(0);
  readonly canUpload = input(false);
  readonly canDownload = input(false);
  readonly canDelete = input(false);
  readonly canList = input(true);

  readonly searchChange = output<string>();
  readonly versionsChange = output<boolean>();
  readonly showDeletedChange = output<boolean>();
  readonly refresh = output<void>();
  readonly createFolder = output<void>();
  readonly download = output<void>();
  readonly remove = output<void>();
  readonly uploads = output<UploadItem[]>();

  protected pick(event: Event): void {
    const input = event.target as HTMLInputElement;
    const items = itemsFromFileList(input.files);
    input.value = '';
    if (items.length > 0) {
      this.uploads.emit(items);
    }
  }
}
