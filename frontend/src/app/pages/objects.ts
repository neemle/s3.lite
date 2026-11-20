import { ChangeDetectionStrategy, Component, computed, effect, inject, input, signal } from '@angular/core';
import { Router, RouterLink } from '@angular/router';
import { formatBytes, formatDate } from '../core/format';
import { ObjectInfo, S3Service, baseName } from '../core/s3.service';
import { ToastService } from '../core/toast.service';

interface Crumb {
  label: string;
  prefix: string;
}

/** How long a link made for an object works. */
const LINK_SECONDS = 3600;

@Component({
  selector: 'app-objects',
  imports: [RouterLink],
  changeDetection: ChangeDetectionStrategy.OnPush,
  template: `
    <div class="page">
      <div class="page-head">
        <div class="grow">
          <h1>{{ bucket() }}</h1>
          <nav class="crumbs" aria-label="Path">
            <a [routerLink]="['/objects']">buckets</a><span class="sep">/</span>
            <a [routerLink]="['/objects', bucket()]">{{ bucket() }}</a>
            @for (crumb of crumbs(); track crumb.prefix) {
              <span class="sep">/</span><a [routerLink]="['/objects', bucket()]" [queryParams]="{ prefix: crumb.prefix }">{{ crumb.label }}</a>
            }
          </nav>
        </div>
        <div class="row">
          <button class="btn" type="button" (click)="newFolder()">New folder</button>
          <label class="btn primary">
            Upload
            <input type="file" multiple hidden (change)="pick($event)" />
          </label>
        </div>
      </div>

      @if (progress()) {
        <p class="muted"><span class="spinner"></span> {{ progress() }}</p>
      }

      <div class="dropzone" [class.over]="dragging()" (dragover)="over($event)" (dragleave)="dragging.set(false)" (drop)="drop($event)">
        @if (loading()) {
          <p class="empty"><span class="spinner"></span> Loading…</p>
        } @else if (folders().length === 0 && objects().length === 0) {
          <p class="empty">Empty. Drop files here to upload.</p>
        } @else {
          <table>
            <thead><tr><th>Name</th><th class="right">Size</th><th>Modified</th><th></th></tr></thead>
            <tbody>
              @if (prefix()) {
                <tr><td colspan="4"><a [routerLink]="['/objects', bucket()]" [queryParams]="{ prefix: up() }">..</a></td></tr>
              }
              @for (folder of folders(); track folder) {
                <tr>
                  <td><a [routerLink]="['/objects', bucket()]" [queryParams]="{ prefix: folder }">{{ name(folder) }}/</a></td>
                  <td class="right muted">–</td>
                  <td class="muted">–</td>
                  <td class="actions"><button class="btn small danger" type="button" (click)="removeFolder(folder)">Delete</button></td>
                </tr>
              }
              @for (object of objects(); track object.key) {
                <tr>
                  <td>{{ name(object.key) }}</td>
                  <td class="right nowrap">{{ size(object.size) }}</td>
                  <td class="muted nowrap">{{ date(object.modified) }}</td>
                  <td class="actions">
                    <button class="btn small" type="button" (click)="download(object)">Download</button>
                    <button class="btn small" type="button" (click)="copyLink(object)">Copy link</button>
                    <button class="btn small danger" type="button" (click)="remove(object)">Delete</button>
                  </td>
                </tr>
              }
            </tbody>
          </table>
        }
      </div>
      @if (next()) {
        <p><button class="btn" type="button" (click)="more()" [disabled]="loading()">Load more</button></p>
      }
    </div>
  `,
})
export class Objects {
  /** Bound from the route. */
  readonly bucket = input.required<string>();
  /** Bound from the query: the folder that is open, ending in a slash. Not set at the top (the router then binds `undefined`). */
  readonly prefixParam = input<string | undefined>(undefined, { alias: 'prefix' });
  protected readonly prefix = computed(() => this.prefixParam() ?? '');

  private readonly s3 = inject(S3Service);
  private readonly toasts = inject(ToastService);
  private readonly router = inject(Router);

  protected readonly folders = signal<string[]>([]);
  protected readonly objects = signal<ObjectInfo[]>([]);
  protected readonly next = signal<string | undefined>(undefined);
  protected readonly loading = signal(false);
  protected readonly progress = signal('');
  protected readonly dragging = signal(false);
  protected readonly date = formatDate;
  protected readonly size = formatBytes;
  protected readonly name = baseName;

  protected readonly up = computed(() => {
    const trimmed = this.prefix().replace(/\/$/, '');
    return trimmed.includes('/') ? trimmed.slice(0, trimmed.lastIndexOf('/') + 1) : '';
  });

  protected readonly crumbs = computed<Crumb[]>(() => {
    const parts = this.prefix().split('/').filter(Boolean);
    return parts.map((label, index) => ({ label, prefix: parts.slice(0, index + 1).join('/') + '/' }));
  });

  constructor() {
    effect(() => {
      // A new bucket or folder starts a new listing.
      this.bucket();
      this.prefix();
      void this.load();
    });
  }

  protected async load(): Promise<void> {
    this.loading.set(true);
    try {
      const listing = await this.s3.list(this.bucket(), this.prefix());
      this.folders.set(listing.folders);
      // The marker object of the folder itself is not an entry of it.
      this.objects.set(listing.objects.filter((object) => object.key !== this.prefix()));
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

  protected async newFolder(): Promise<void> {
    const name = prompt('Folder name')?.trim().replace(/^\/+|\/+$/g, '');
    if (!name) {
      return;
    }
    try {
      await this.s3.createFolder(this.bucket(), this.prefix() + name);
      await this.router.navigate(['/objects', this.bucket()], { queryParams: { prefix: `${this.prefix()}${name}/` } });
    } catch (error) {
      this.toasts.error(error);
    }
  }

  protected pick(event: Event): void {
    const input = event.target as HTMLInputElement;
    void this.upload(Array.from(input.files ?? []));
    input.value = '';
  }

  protected over(event: DragEvent): void {
    event.preventDefault();
    this.dragging.set(true);
  }

  protected drop(event: DragEvent): void {
    event.preventDefault();
    this.dragging.set(false);
    void this.upload(Array.from(event.dataTransfer?.files ?? []));
  }

  private async upload(files: File[]): Promise<void> {
    let done = 0;
    for (const file of files) {
      this.progress.set(`Uploading ${file.name} (${done + 1} of ${files.length})…`);
      try {
        await this.s3.put(this.bucket(), this.prefix() + file.name, file);
        done++;
      } catch (error) {
        this.toasts.error(error);
      }
    }
    this.progress.set('');
    if (done > 0) {
      this.toasts.success(done === 1 ? 'Uploaded 1 file' : `Uploaded ${done} files`);
      await this.load();
    }
  }

  protected async download(object: ObjectInfo): Promise<void> {
    try {
      const link = document.createElement('a');
      link.href = await this.s3.link(this.bucket(), object.key, 300);
      link.download = baseName(object.key);
      link.click();
    } catch (error) {
      this.toasts.error(error);
    }
  }

  protected async copyLink(object: ObjectInfo): Promise<void> {
    try {
      await navigator.clipboard.writeText(await this.s3.link(this.bucket(), object.key, LINK_SECONDS));
      this.toasts.success('Link copied, it works for an hour');
    } catch (error) {
      this.toasts.error(error);
    }
  }

  protected async remove(object: ObjectInfo): Promise<void> {
    if (!confirm(`Delete ${object.key}?`)) {
      return;
    }
    try {
      await this.s3.delete(this.bucket(), object.key);
      this.objects.update((list) => list.filter((entry) => entry.key !== object.key));
    } catch (error) {
      this.toasts.error(error);
    }
  }

  protected async removeFolder(folder: string): Promise<void> {
    try {
      const keys = await this.s3.keysBelow(this.bucket(), folder);
      if (!confirm(`Delete ${folder} with ${keys.length} object${keys.length === 1 ? '' : 's'} in it?`)) {
        return;
      }
      for (const key of keys) {
        await this.s3.delete(this.bucket(), key);
      }
      this.toasts.success(`Deleted ${keys.length} object${keys.length === 1 ? '' : 's'}`);
      await this.load();
    } catch (error) {
      this.toasts.error(error);
    }
  }
}
