import { ChangeDetectionStrategy, Component, effect, inject, input, output, signal } from '@angular/core';
import { DialogService } from '../core/dialog.service';
import { I18n, TranslatePipe } from '../core/i18n';
import { ObjectVersion, S3Service, baseName } from '../core/s3.service';
import { ToastService } from '../core/toast.service';
import { Dropdown } from '../shared/dropdown';
import { Icon } from '../shared/icon';
import { Modal } from '../shared/modal';

/** The earlier versions of a file, with what can be done with each: download, make current, delete for good. */
@Component({
  selector: 'app-versions-dialog',
  imports: [Dropdown, Icon, Modal, TranslatePipe],
  changeDetection: ChangeDetectionStrategy.OnPush,
  styles: `
    .muted-cell { color: var(--text-3); }
    p.marker { color: var(--text-2); margin-top: var(--s3); }
  `,
  template: `
    <app-modal [wide]="true" [open]="key() !== null" [title]="'ver.title' | t: { name: name() }" [description]="'ver.desc' | t" (closed)="closed.emit()">
      @if (loading()) {
        <p class="muted"><span class="spinner"></span> {{ 'common.loading' | t }}</p>
      } @else if (onlyCurrent()) {
        <p class="muted">{{ 'ver.empty' | t }}</p>
      } @else {
        <div class="table-wrap">
          <table class="table">
            <thead>
              <tr>
                <th>{{ 'ver.col.when' | t }}</th>
                <th class="num">{{ 'ver.col.size' | t }}</th>
                <th>{{ 'ver.col.state' | t }}</th>
                <th class="actions"><span class="sr-only">{{ 'common.actions' | t }}</span></th>
              </tr>
            </thead>
            <tbody>
              @for (version of versions(); track version.versionId) {
                <tr>
                  <td [title]="i18n.date(version.modified, 'long')">{{ i18n.date(version.modified) }}</td>
                  <td class="num">{{ version.deleteMarker ? '–' : i18n.bytes(version.size) }}</td>
                  <td>
                    <span class="badge" [class.ok]="version.latest && !version.deleteMarker" [class.warn]="version.deleteMarker">{{ stateLabel(version) }}</span>
                  </td>
                  <td class="actions">
                    <app-dropdown [label]="'common.more' | t" [iconOnly]="true" align="end">
                      <ng-container trigger><app-icon name="more" [size]="18" /></ng-container>
                      @if (!version.deleteMarker) {
                        <button type="button" (click)="download(version)"><app-icon name="download" [size]="16" />{{ 'ver.download' | t }}</button>
                        @if (!version.latest) {
                          <button type="button" (click)="restore(version)"><app-icon name="refresh" [size]="16" />{{ 'ver.restore' | t }}</button>
                        }
                      } @else if (version.latest) {
                        <button type="button" (click)="undelete(version)"><app-icon name="refresh" [size]="16" />{{ 'ver.undelete' | t }}</button>
                      }
                      @if (!version.deleteMarker) {
                        <div class="sep"></div>
                        <button type="button" class="danger" (click)="remove(version)"><app-icon name="trash" [size]="16" />{{ 'ver.remove' | t }}</button>
                      }
                    </app-dropdown>
                  </td>
                </tr>
              }
            </tbody>
          </table>
        </div>
        @if (hasMarker()) {
          <p class="marker">{{ 'ver.marker' | t }}</p>
        }
      }
      <ng-container footer><button type="button" class="btn" (click)="closed.emit()">{{ 'common.close' | t }}</button></ng-container>
    </app-modal>
  `,
})
export class VersionsDialog {
  readonly key = input.required<string | null>();
  readonly bucket = input.required<string>();
  readonly closed = output<void>();
  /** A version was restored or deleted: the list of files behind may have changed. */
  readonly changed = output<void>();

  protected readonly i18n = inject(I18n);
  protected readonly versions = signal<ObjectVersion[]>([]);
  protected readonly loading = signal(false);
  private readonly s3 = inject(S3Service);
  private readonly toasts = inject(ToastService);
  private readonly dialogs = inject(DialogService);

  constructor() {
    effect(() => {
      const key = this.key();
      this.versions.set([]);
      if (key !== null) {
        void this.load(this.bucket(), key);
      }
    });
  }

  protected name(): string {
    return baseName(this.key() ?? '');
  }

  /** A bucket that keeps no versions lists its one file as the version `null`: there is nothing more to show. */
  protected onlyCurrent(): boolean {
    const versions = this.versions();
    return versions.length === 0 || (versions.length === 1 && (versions[0].versionId === 'null' || versions[0].versionId === ''));
  }

  protected hasMarker(): boolean {
    return this.versions().some((version) => version.deleteMarker);
  }

  protected stateLabel(version: ObjectVersion): string {
    if (version.deleteMarker) {
      return this.i18n.t('ver.deleted');
    }
    return this.i18n.t(version.latest ? 'ver.current' : 'ver.older');
  }

  private async load(bucket: string, key: string): Promise<void> {
    this.loading.set(true);
    try {
      const versions = await this.s3.versions(bucket, key);
      if (this.key() === key) {
        this.versions.set(versions);
      }
    } catch (error) {
      this.toasts.error(error);
    } finally {
      this.loading.set(false);
    }
  }

  protected async download(version: ObjectVersion): Promise<void> {
    try {
      const url = await this.s3.link(this.bucket(), version.key, 300, baseName(version.key), version.versionId);
      window.open(url, '_blank', 'noopener');
    } catch (error) {
      this.toasts.error(error);
    }
  }

  /** Copying a version over its own key writes it again as the newest one. */
  protected restore(version: ObjectVersion): Promise<void> {
    return this.run(() => this.s3.copy(this.bucket(), version.key, version.key, version.versionId), 'ver.restored');
  }

  /** Taking the delete marker away uncovers the version below it. */
  protected undelete(version: ObjectVersion): Promise<void> {
    return this.run(() => this.s3.deleteVersion(this.bucket(), version.key, version.versionId), 'ver.undeleted');
  }

  protected async remove(version: ObjectVersion): Promise<void> {
    const confirmed = await this.dialogs.confirm({ title: this.i18n.t('ver.remove.title'), message: this.i18n.t('ver.remove.body'), confirm: this.i18n.t('common.delete'), cancel: this.i18n.t('common.cancel'), danger: true });
    if (confirmed) {
      await this.run(() => this.s3.deleteVersion(this.bucket(), version.key, version.versionId), 'ver.removed');
    }
  }

  private async run(action: () => Promise<void>, done: 'ver.restored' | 'ver.undeleted' | 'ver.removed'): Promise<void> {
    try {
      await action();
      this.toasts.success(this.i18n.t(done));
      this.changed.emit();
      const key = this.key();
      if (key !== null) {
        await this.load(this.bucket(), key);
      }
    } catch (error) {
      this.toasts.error(error);
    }
  }
}
