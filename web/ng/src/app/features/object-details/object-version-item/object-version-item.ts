import {
  ChangeDetectionStrategy,
  Component,
  computed,
  input,
  output,
} from '@angular/core';
import { MatIconButton } from '@angular/material/button';
import { MatIcon } from '@angular/material/icon';
import { MatTooltip } from '@angular/material/tooltip';
import { BucketObject } from '../../../api/models/bucket-object';
import { formatDate, niceBytes } from '../logic/format';
import { ObjectCapabilities } from '../logic/object-capabilities';

export type VersionAction =
  'select' | 'preview' | 'download' | 'share' | 'restore' | 'delete';

export interface VersionEvent {
  readonly action: VersionAction;
  readonly version: BucketObject;
}

interface VersionButton {
  readonly action: Exclude<VersionAction, 'select'>;
  readonly icon: string;
  readonly label: string;
  readonly disabled: boolean;
}

/** One row of the version list (React: FileVersionItem). */
@Component({
  selector: 'app-object-version-item',
  imports: [MatIconButton, MatIcon, MatTooltip],
  templateUrl: './object-version-item.html',
  styleUrl: './object-version-item.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class ObjectVersionItem {
  readonly version = input.required<BucketObject>();
  readonly caps = input.required<ObjectCapabilities>();
  readonly selected = input(false);
  readonly acted = output<VersionEvent>();

  protected readonly badge = computed(() => {
    const version = this.version();
    return version.is_delete_marker
      ? 'Delete marker'
      : version.is_latest
        ? 'Latest'
        : '';
  });
  protected readonly modified = computed(() =>
    formatDate(this.version().last_modified),
  );
  protected readonly size = computed(() => niceBytes(this.version().size));
  protected readonly buttons = computed<VersionButton[]>(() =>
    this.buildButtons(),
  );

  protected emit(action: VersionAction): void {
    this.acted.emit({ action, version: this.version() });
  }

  private buildButtons(): VersionButton[] {
    const { is_delete_marker: marker, is_latest: latest } = this.version();
    const noRead = !!marker || !this.caps().get;
    const buttons: VersionButton[] = [
      {
        action: 'preview',
        icon: 'visibility',
        label: 'Preview',
        disabled: noRead,
      },
      {
        action: 'download',
        icon: 'download',
        label: 'Download this version',
        disabled: noRead,
      },
      {
        action: 'share',
        icon: 'share',
        label: 'Share this version',
        disabled: noRead,
      },
      {
        action: 'restore',
        icon: 'restore',
        label: 'Restore this version',
        disabled: noRead || !!latest,
      },
    ];
    return this.caps().delete
      ? [
          ...buttons,
          {
            action: 'delete',
            icon: 'delete',
            label: 'Delete this version',
            disabled: false,
          },
        ]
      : buttons;
  }
}
