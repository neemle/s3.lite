import { ChangeDetectionStrategy, Component, computed, effect, inject, input, signal, untracked } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { Router, RouterLink } from '@angular/router';
import { AccessService } from '../core/access.service';
import { DialogService } from '../core/dialog.service';
import { I18n, TranslatePipe } from '../core/i18n';
import { ObjectInfo, ObjectVersion, S3Service, baseName } from '../core/s3.service';
import { ToastService } from '../core/toast.service';
import { Dropdown } from '../shared/dropdown';
import { Icon } from '../shared/icon';
import { BucketSettingsDialog } from './bucket-settings-dialog';
import { DetailsDialog } from './details-dialog';
import { iconFor } from './file-kind';
import { ShareDialog } from './share-dialog';
import { VersionsDialog } from './versions-dialog';
import { UploadQueue } from './upload-queue.service';

interface Entry {
  kind: 'folder' | 'file';
  key: string;
  name: string;
  size: number;
  modified: Date | null;
  /** The file was deleted in a bucket that keeps versions; it can be brought back. */
  deleted?: boolean;
}

type SortBy = 'name' | 'size' | 'date';

/** The file manager: the folders and files of a bucket, and what a user does with them. */
@Component({
  selector: 'app-browser-page',
  imports: [BucketSettingsDialog, DetailsDialog, Dropdown, FormsModule, Icon, RouterLink, ShareDialog, TranslatePipe, VersionsDialog],
  changeDetection: ChangeDetectionStrategy.OnPush,
  styles: `
    .toolbar { display: flex; align-items: center; gap: var(--s3); flex-wrap: wrap; padding: var(--s3) var(--s4); border-bottom: 1px solid var(--line); min-height: 3.5rem; }
    .toolbar .selection { display: flex; align-items: center; gap: var(--s3); flex: 1; }
    .toolbar select { width: auto; }
    tr.gone td { color: var(--text-3); }
    tr.gone .link { color: var(--text-2); text-decoration: line-through; }
    .list { position: relative; }
    .drop { position: absolute; inset: 0; z-index: 5; display: grid; place-items: center; background: color-mix(in srgb, var(--accent-soft) 88%, transparent); border: 2px dashed var(--accent); border-radius: var(--r-md); color: var(--accent); font-weight: 600; text-align: center; padding: var(--s5); pointer-events: none; }
    .name { display: flex; align-items: center; gap: var(--s3); min-width: 0; }
    .name .ico { color: var(--text-3); }
    .name .folder-ico { color: var(--accent); }
    .name button.link, .name a { color: var(--text); font-weight: 500; overflow-wrap: anywhere; text-align: left; }
    .name a:hover, .name button.link:hover { color: var(--accent); text-decoration: none; }
    td.date { color: var(--text-2); white-space: nowrap; }
    .up td { color: var(--text-2); }
    .skeleton.row-sk { height: 1.25rem; }
    .skeleton-rows { display: grid; gap: var(--s4); padding: var(--s5); }
  `,
  template: `
    <div class="page">
      <nav class="crumbs" [attr.aria-label]="'browser.location' | t">
        <a routerLink="/files">{{ 'files.title' | t }}</a><span class="sep">/</span>
        @if (crumbs().length === 0) {
          <span class="current">{{ bucket() }}</span>
        } @else {
          <a [routerLink]="['/files', bucket()]">{{ bucket() }}</a>
          @for (crumb of crumbs(); track crumb.prefix; let last = $last) {
            <span class="sep">/</span>
            @if (last) {
              <span class="current">{{ crumb.label }}</span>
            } @else {
              <a [routerLink]="['/files', bucket()]" [queryParams]="{ prefix: crumb.prefix }">{{ crumb.label }}</a>
            }
          }
        }
      </nav>

      <div class="page-head">
        <h1>{{ title() }}</h1>
        <div class="row">
          <button type="button" class="btn ghost icon" [attr.aria-label]="'browser.settings' | t" [title]="'browser.settings' | t" (click)="settingsOpen.set(true)"><app-icon name="sliders" [size]="18" /></button>
          <button type="button" class="btn" [disabled]="!canWrite()" (click)="newFolder()"><app-icon name="folder-plus" [size]="16" />{{ 'browser.newFolder' | t }}</button>
          <label class="btn primary" [class.disabled]="!canWrite()" [attr.aria-disabled]="!canWrite()">
            <app-icon name="upload" [size]="16" />{{ 'browser.upload' | t }}
            <input type="file" multiple hidden [disabled]="!canWrite()" (change)="pick($event)" />
          </label>
        </div>
      </div>

      @if (!canWrite()) {
        <p class="alert warn"><app-icon name="lock" [size]="18" /><span>{{ 'browser.noWrite' | t }}</span></p>
      }

      <div class="card flush list" (dragover)="over($event)" (dragleave)="leave($event)" (drop)="drop($event)">
        <div class="toolbar">
          @if (selected().size > 0) {
            <div class="selection">
              <strong>{{ 'common.selected' | t: { count: selected().size } }}</strong>
              <button type="button" class="btn danger sm" [disabled]="!canWrite()" (click)="removeSelected()"><app-icon name="trash" [size]="14" />{{ 'browser.delete' | t }}</button>
              <button type="button" class="btn ghost sm" (click)="selected.set(emptySet)">{{ 'common.cancel' | t }}</button>
            </div>
          } @else {
            <div class="search">
              <app-icon class="ico" name="search" [size]="16" />
              <input class="input" type="search" [placeholder]="'browser.filter' | t" [attr.aria-label]="'browser.filter' | t" [ngModel]="filter()" (ngModelChange)="filter.set($event)" />
            </div>
            <div class="grow"></div>
            <label class="row tight muted">
              <input type="checkbox" [ngModel]="showDeleted()" (ngModelChange)="setShowDeleted($event)" />
              {{ 'browser.showDeleted' | t }}
            </label>
            <label class="row tight muted" for="sort-by">{{ 'browser.sort' | t }}
              <select id="sort-by" class="select" [ngModel]="sortBy()" (ngModelChange)="sortBy.set($event)">
                <option value="name">{{ 'browser.sort.name' | t }}</option>
                <option value="size">{{ 'browser.sort.size' | t }}</option>
                <option value="date">{{ 'browser.sort.date' | t }}</option>
              </select>
            </label>
            <button type="button" class="btn ghost icon" [attr.aria-label]="'common.refresh' | t" [title]="'common.refresh' | t" (click)="load()"><app-icon name="refresh" [size]="18" /></button>
          }
        </div>

        @if (loading() && entries().length === 0) {
          <div class="skeleton-rows"><span class="skeleton row-sk"></span><span class="skeleton row-sk"></span><span class="skeleton row-sk"></span><span class="skeleton row-sk"></span></div>
        } @else if (allEntries().length === 0) {
          <div class="empty">
            <app-icon class="ico-big" name="folder" [size]="44" />
            <h3>{{ 'browser.empty.title' | t }}</h3>
            <p>{{ 'browser.empty.body' | t }}</p>
          </div>
        } @else if (entries().length === 0) {
          <div class="empty"><p>{{ 'common.noMatch' | t: { query: filter() } }}</p></div>
        } @else {
          <div class="table-wrap" style="border: 0; border-radius: 0">
            <table class="table">
              <thead>
                <tr>
                  <th class="select-col"><input type="checkbox" [attr.aria-label]="'browser.selectAll' | t" [checked]="allSelected()" (change)="toggleAll($event)" /></th>
                  <th>{{ 'common.name' | t }}</th>
                  <th class="right">{{ 'common.size' | t }}</th>
                  <th>{{ 'common.modified' | t }}</th>
                  <th class="actions"><span class="sr-only">{{ 'common.actions' | t }}</span></th>
                </tr>
              </thead>
              <tbody>
                @if (prefix() !== '') {
                  <tr class="up">
                    <td class="select-col"></td>
                    <td colspan="4"><a class="row tight" [routerLink]="['/files', bucket()]" [queryParams]="{ prefix: up() || null }"><app-icon name="arrow-up" [size]="16" />{{ 'browser.up' | t }}</a></td>
                  </tr>
                }
                @for (entry of entries(); track entry.key) {
                  <tr [class.selected]="selected().has(entry.key)" [class.gone]="entry.deleted">
                    <td class="select-col"><input type="checkbox" [attr.aria-label]="'browser.selectRow' | t: { name: entry.name }" [checked]="selected().has(entry.key)" (change)="toggle(entry.key)" /></td>
                    <td>
                      <div class="name">
                        @if (entry.kind === 'folder') {
                          <app-icon class="folder-ico" name="folder" [size]="20" />
                          <a [routerLink]="['/files', bucket()]" [queryParams]="{ prefix: entry.key }">{{ entry.name }}</a>
                        } @else {
                          <app-icon [name]="icon(entry.name)" [size]="20" />
                          @if (entry.deleted) {
                            <button type="button" class="link" (click)="versionsOf.set(entry.key)">{{ entry.name }}</button>
                            <span class="badge warn">{{ 'browser.deletedBadge' | t }}</span>
                          } @else {
                            <button type="button" class="link" (click)="details.set(entry.key)">{{ entry.name }}</button>
                          }
                        }
                      </div>
                    </td>
                    <td class="right num">{{ entry.kind === 'file' && !entry.deleted ? i18n.bytes(entry.size) : '–' }}</td>
                    <td class="date" [title]="i18n.date(entry.modified, 'long')">{{ entry.kind === 'file' ? i18n.ago(entry.modified) : '' }}</td>
                    <td class="actions">
                      <app-dropdown [label]="'common.more' | t" [iconOnly]="true">
                        <ng-container trigger><app-icon name="more" [size]="18" /></ng-container>
                        @if (entry.deleted) {
                          <button type="button" (click)="versionsOf.set(entry.key)"><app-icon name="clock" [size]="16" />{{ 'ver.menu' | t }}</button>
                        } @else if (entry.kind === 'file') {
                          <button type="button" (click)="download(entry)"><app-icon name="download" [size]="16" />{{ 'browser.download' | t }}</button>
                          <button type="button" (click)="share.set(entry.key)"><app-icon name="link" [size]="16" />{{ 'browser.share' | t }}</button>
                          <button type="button" (click)="details.set(entry.key)"><app-icon name="info" [size]="16" />{{ 'browser.details' | t }}</button>
                          <button type="button" (click)="versionsOf.set(entry.key)"><app-icon name="clock" [size]="16" />{{ 'ver.menu' | t }}</button>
                          <button type="button" [disabled]="!canWrite()" (click)="rename(entry)"><app-icon name="pencil" [size]="16" />{{ 'browser.rename' | t }}</button>
                        }
                        @if (!entry.deleted) {
                          <button type="button" (click)="copyPath(entry)"><app-icon name="copy" [size]="16" />{{ 'browser.copyPath' | t }}</button>
                          <div class="sep"></div>
                          <button type="button" class="danger" [disabled]="!canWrite()" (click)="removeEntries([entry])"><app-icon name="trash" [size]="16" />{{ 'browser.delete' | t }}</button>
                        }
                      </app-dropdown>
                    </td>
                  </tr>
                }
              </tbody>
            </table>
          </div>
        }

        @if (next()) {
          <div class="row" style="justify-content: center; padding: var(--s3); border-top: 1px solid var(--line)">
            <button type="button" class="btn" [disabled]="loading()" (click)="more()">{{ 'browser.loadMore' | t }}</button>
          </div>
        }
        @if (dragging()) {
          <div class="drop"><span>{{ 'browser.dropHere' | t: { path: location() } }}</span></div>
        }
      </div>
    </div>

    <app-share-dialog [key]="share()" [bucket]="bucket()" [name]="shareName()" (closed)="share.set(null)" />
    <app-details-dialog [key]="details()" [bucket]="bucket()" (closed)="details.set(null)" />
    <app-versions-dialog [key]="versionsOf()" [bucket]="bucket()" (closed)="versionsOf.set(null)" (changed)="load()" />
    <app-bucket-settings-dialog [open]="settingsOpen()" [bucket]="bucket()" (closed)="settingsOpen.set(false)" (changed)="load()" />
  `,
})
export class BrowserPage {
  /** Bound from the route. */
  readonly bucket = input.required<string>();
  /** Bound from the query: the open folder, ending in a slash. Not set at the top (the router then binds `undefined`). */
  readonly prefixParam = input<string | undefined>(undefined, { alias: 'prefix' });

  protected readonly i18n = inject(I18n);
  private readonly s3 = inject(S3Service);
  private readonly access = inject(AccessService);
  private readonly dialogs = inject(DialogService);
  private readonly toasts = inject(ToastService);
  private readonly queue = inject(UploadQueue);
  private readonly router = inject(Router);

  protected readonly prefix = computed(() => this.prefixParam() ?? '');
  protected readonly folders = signal<string[]>([]);
  protected readonly objects = signal<ObjectInfo[]>([]);
  protected readonly next = signal<string | undefined>(undefined);
  protected readonly loading = signal(false);
  protected readonly canWrite = signal(true);
  protected readonly filter = signal('');
  protected readonly sortBy = signal<SortBy>('name');
  protected readonly selected = signal<ReadonlySet<string>>(new Set());
  protected readonly emptySet: ReadonlySet<string> = new Set();
  protected readonly dragging = signal(false);
  protected readonly share = signal<string | null>(null);
  protected readonly details = signal<string | null>(null);
  protected readonly versionsOf = signal<string | null>(null);
  protected readonly showDeleted = signal(false);
  private readonly deleted = signal<ObjectVersion[]>([]);
  protected readonly settingsOpen = signal(false);

  protected readonly title = computed(() => baseName(this.prefix()) || this.bucket());
  protected readonly location = computed(() => `${this.bucket()}/${this.prefix()}`);
  protected readonly shareName = computed(() => baseName(this.share() ?? ''));
  protected readonly up = computed(() => {
    const trimmed = this.prefix().replace(/\/$/, '');
    return trimmed.includes('/') ? trimmed.slice(0, trimmed.lastIndexOf('/') + 1) : '';
  });
  protected readonly crumbs = computed(() => {
    const parts = this.prefix().split('/').filter(Boolean);
    return parts.map((label, index) => ({ label, prefix: parts.slice(0, index + 1).join('/') + '/' }));
  });

  /** Everything the folder holds that is loaded: folders first, then the files, before the filter and the sort. */
  protected readonly allEntries = computed<Entry[]>(() => [
    ...this.folders().map((key) => ({ kind: 'folder' as const, key, name: baseName(key), size: 0, modified: null })),
    // The marker object of the folder itself is not an entry of it.
    ...this.objects().filter((object) => object.key !== this.prefix()).map((object) => ({ kind: 'file' as const, key: object.key, name: baseName(object.key), size: object.size, modified: object.modified })),
    ...this.deleted().map((version) => ({ kind: 'file' as const, key: version.key, name: baseName(version.key), size: 0, modified: version.modified, deleted: true })),
  ]);

  protected readonly entries = computed<Entry[]>(() => {
    const query = this.filter().trim().toLowerCase();
    const sort = this.sortBy();
    const collator = new Intl.Collator(this.i18n.lang(), { numeric: true, sensitivity: 'base' });
    return this.allEntries()
      .filter((entry) => entry.name.toLowerCase().includes(query))
      .sort((a, b) => {
        if (a.kind !== b.kind) {
          return a.kind === 'folder' ? -1 : 1;
        }
        if (sort === 'size' && a.kind === 'file') {
          return b.size - a.size || collator.compare(a.name, b.name);
        }
        if (sort === 'date' && a.kind === 'file') {
          return (b.modified?.getTime() ?? 0) - (a.modified?.getTime() ?? 0) || collator.compare(a.name, b.name);
        }
        return collator.compare(a.name, b.name);
      });
  });

  protected readonly allSelected = computed(() => this.entries().length > 0 && this.entries().every((entry) => this.selected().has(entry.key)));

  constructor() {
    effect(() => {
      // A new bucket or folder starts a new listing with nothing selected and no filter.
      this.bucket();
      this.prefix();
      untracked(() => {
        this.selected.set(this.emptySet);
        this.filter.set('');
        void this.load();
      });
    });
    effect(() => {
      // Files that arrived in the queue show up in the list.
      if (this.queue.finished() > 0) {
        untracked(() => void this.load());
      }
    });
    effect(() => {
      const bucket = this.bucket();
      untracked(() => void this.checkAccess(bucket));
    });
  }

  protected icon(name: string): ReturnType<typeof iconFor> {
    return iconFor(name);
  }

  private async checkAccess(bucket: string): Promise<void> {
    try {
      const account = await this.access.account();
      const found = (account.Buckets ?? []).find((entry) => entry.name === bucket);
      this.canWrite.set(found?.access?.write !== false);
    } catch {
      this.canWrite.set(true);
    }
  }

  protected async load(): Promise<void> {
    this.loading.set(true);
    try {
      const listing = await this.s3.list(this.bucket(), this.prefix());
      this.deleted.set(this.showDeleted() ? await this.s3.deletedIn(this.bucket(), this.prefix()).catch(() => []) : []);
      this.folders.set(listing.folders);
      this.objects.set(listing.objects);
      this.next.set(listing.next);
    } catch (error) {
      this.toasts.error(error);
      this.folders.set([]);
      this.objects.set([]);
      this.next.set(undefined);
    } finally {
      this.loading.set(false);
    }
  }

  protected setShowDeleted(on: boolean): void {
    this.showDeleted.set(on);
    void this.load();
  }

  protected async more(): Promise<void> {
    const token = this.next();
    if (!token) {
      return;
    }
    this.loading.set(true);
    try {
      const listing = await this.s3.list(this.bucket(), this.prefix(), token);
      this.folders.update((list) => [...list, ...listing.folders.filter((folder) => !list.includes(folder))]);
      this.objects.update((list) => [...list, ...listing.objects]);
      this.next.set(listing.next);
    } catch (error) {
      this.toasts.error(error);
    } finally {
      this.loading.set(false);
    }
  }

  protected toggle(key: string): void {
    this.selected.update((current) => {
      const copy = new Set(current);
      if (!copy.delete(key)) {
        copy.add(key);
      }
      return copy;
    });
  }

  protected toggleAll(event: Event): void {
    this.selected.set((event.target as HTMLInputElement).checked ? new Set(this.entries().map((entry) => entry.key)) : this.emptySet);
  }

  protected async newFolder(): Promise<void> {
    const name = await this.dialogs.prompt({
      title: this.i18n.t('browser.newFolder'),
      label: this.i18n.t('browser.folderName'),
      hint: this.i18n.t('browser.folderHint'),
      confirm: this.i18n.t('common.create'),
      cancel: this.i18n.t('common.cancel'),
      validate: (value) => (value.includes('/') ? this.i18n.t('browser.nameInvalid') : null),
    });
    if (!name) {
      return;
    }
    try {
      await this.s3.createFolder(this.bucket(), this.prefix() + name);
      this.toasts.success(this.i18n.t('browser.folderCreated', { name }));
      await this.router.navigate(['/files', this.bucket()], { queryParams: { prefix: `${this.prefix()}${name}/` } });
    } catch (error) {
      this.toasts.error(error);
    }
  }

  protected pick(event: Event): void {
    const input = event.target as HTMLInputElement;
    this.queue.add(this.bucket(), this.prefix(), Array.from(input.files ?? []));
    input.value = '';
  }

  protected over(event: DragEvent): void {
    if (this.canWrite() && event.dataTransfer?.types.includes('Files')) {
      event.preventDefault();
      this.dragging.set(true);
    }
  }

  protected leave(event: DragEvent): void {
    // Moving over a child of the list also fires a leave; only leaving the list itself ends the drag.
    if (!(event.currentTarget as HTMLElement).contains(event.relatedTarget as Node | null)) {
      this.dragging.set(false);
    }
  }

  protected drop(event: DragEvent): void {
    event.preventDefault();
    this.dragging.set(false);
    if (this.canWrite()) {
      this.queue.add(this.bucket(), this.prefix(), Array.from(event.dataTransfer?.files ?? []));
    }
  }

  protected async download(entry: Entry): Promise<void> {
    try {
      const link = document.createElement('a');
      link.href = await this.s3.link(this.bucket(), entry.key, 300, entry.name);
      link.rel = 'noopener';
      link.click();
    } catch (error) {
      this.toasts.error(error);
    }
  }

  protected async copyPath(entry: Entry): Promise<void> {
    try {
      await navigator.clipboard.writeText(`${this.bucket()}/${entry.key}`);
      this.toasts.success(this.i18n.t('common.copied'));
    } catch (error) {
      this.toasts.error(error);
    }
  }

  protected async rename(entry: Entry): Promise<void> {
    const taken = new Set(this.allEntries().map((other) => other.name));
    const name = await this.dialogs.prompt({
      title: this.i18n.t('browser.rename.title', { name: entry.name }),
      label: this.i18n.t('browser.rename.label'),
      initial: entry.name,
      confirm: this.i18n.t('browser.rename'),
      cancel: this.i18n.t('common.cancel'),
      validate: (value) => (value.includes('/') ? this.i18n.t('browser.nameInvalid') : value !== entry.name && taken.has(value) ? this.i18n.t('browser.nameExists') : null),
    });
    if (!name || name === entry.name) {
      return;
    }
    try {
      // S3 has no rename: the file is copied under the new name and the old one removed.
      await this.s3.copy(this.bucket(), entry.key, this.prefix() + name);
      await this.s3.delete(this.bucket(), entry.key);
      await this.load();
    } catch (error) {
      this.toasts.error(error);
    }
  }

  protected removeSelected(): Promise<void> {
    return this.removeEntries(this.allEntries().filter((entry) => this.selected().has(entry.key)));
  }

  protected async removeEntries(entries: Entry[]): Promise<void> {
    if (entries.length === 0) {
      return;
    }
    const single = entries.length === 1;
    const confirmed = await this.dialogs.confirm({
      title: single ? this.i18n.t('browser.deleteOne.title', { name: entries[0].name }) : this.i18n.t('browser.deleteMany.title', { count: entries.length }),
      message: single && entries[0].kind === 'file' ? this.i18n.t('browser.deleteOne.body') : this.i18n.t('browser.deleteMany.body'),
      confirm: this.i18n.t('common.delete'),
      cancel: this.i18n.t('common.cancel'),
      danger: true,
    });
    if (!confirmed) {
      return;
    }
    try {
      for (const entry of entries) {
        const keys = entry.kind === 'folder' ? await this.s3.keysBelow(this.bucket(), entry.key) : [entry.key];
        for (const key of keys) {
          await this.s3.delete(this.bucket(), key);
        }
      }
      this.toasts.success(this.i18n.t('browser.deleted', { count: entries.length }));
    } catch (error) {
      this.toasts.error(error);
    }
    this.selected.set(this.emptySet);
    await this.load();
  }
}
