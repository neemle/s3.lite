import { ChangeDetectionStrategy, Component, OnInit, computed, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { RouterLink } from '@angular/router';
import { AccessService, AccountBucket } from '../core/access.service';
import { DialogService } from '../core/dialog.service';
import { I18n, TranslatePipe } from '../core/i18n';
import { S3Service } from '../core/s3.service';
import { ToastService } from '../core/toast.service';
import { Dropdown } from '../shared/dropdown';
import { Icon } from '../shared/icon';
import { Modal } from '../shared/modal';

/** The rule for a bucket name: 3 to 63 lowercase letters, digits, dots and hyphens; begin and end with a letter or a digit. */
export function bucketNameProblem(name: string): boolean {
  return !/^[a-z0-9][a-z0-9.-]{1,61}[a-z0-9]$/.test(name) || name.includes('..') || /^\d+\.\d+\.\d+\.\d+$/.test(name);
}

/** The first page of the files area: the buckets the user can open, with what is in each. */
@Component({
  selector: 'app-buckets-page',
  imports: [Dropdown, FormsModule, Icon, Modal, RouterLink, TranslatePipe],
  changeDetection: ChangeDetectionStrategy.OnPush,
  styles: `
    .card.bucket { display: grid; gap: var(--s3); align-content: start; transition: border-color var(--t) var(--ease), box-shadow var(--t) var(--ease); }
    .card.bucket:hover { border-color: var(--line-strong); box-shadow: 0 2px 10px rgb(12 20 34 / 8%); }
    .top { display: flex; align-items: center; gap: var(--s3); }
    .top .icon { display: grid; place-items: center; width: 2.5rem; height: 2.5rem; border-radius: var(--r-sm); background: var(--accent-soft); color: var(--accent); flex: none; }
    .top a.name { flex: 1; min-width: 0; font-size: var(--fs-lg); font-weight: 600; color: var(--text); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    .stats { display: flex; gap: var(--s5); color: var(--text-2); }
    .stats strong { display: block; color: var(--text); font-size: var(--fs-xl); font-weight: 600; font-variant-numeric: tabular-nums; }
    .badges { display: flex; gap: var(--s1); flex-wrap: wrap; min-height: 1.4rem; }
    .skeleton.card-sk { height: 9rem; border-radius: var(--r-md); }
  `,
  template: `
    <div class="page">
      <div class="page-head">
        <div>
          <h1>{{ 'files.title' | t }}</h1>
          <p>{{ 'files.subtitle' | t }}</p>
        </div>
        <div class="row">
          <div class="search">
            <app-icon class="ico" name="search" [size]="16" />
            <input class="input" type="search" [placeholder]="'files.search' | t" [attr.aria-label]="'files.search' | t" [ngModel]="query()" (ngModelChange)="query.set($event)" />
          </div>
          <button type="button" class="btn primary" (click)="openCreate()"><app-icon name="plus" [size]="16" />{{ 'files.createBucket' | t }}</button>
        </div>
      </div>

      @if (loading() && buckets().length === 0) {
        <div class="grid cols-3"><span class="skeleton card-sk"></span><span class="skeleton card-sk"></span><span class="skeleton card-sk"></span></div>
      } @else if (buckets().length === 0) {
        <div class="card empty">
          <app-icon class="ico-big" name="bucket" [size]="44" />
          <h3>{{ 'files.empty.title' | t }}</h3>
          <p>{{ 'files.empty.body' | t }}</p>
          <button type="button" class="btn primary" (click)="openCreate()"><app-icon name="plus" [size]="16" />{{ 'files.createBucket' | t }}</button>
        </div>
      } @else if (shown().length === 0) {
        <div class="card empty"><p>{{ 'common.noMatch' | t: { query: query() } }}</p></div>
      } @else {
        <div class="grid cols-3">
          @for (bucket of shown(); track bucket.name) {
            <article class="card bucket">
              <div class="top">
                <span class="icon"><app-icon name="bucket" [size]="20" /></span>
                <a class="name" [routerLink]="['/files', bucket.name]" [title]="bucket.name">{{ bucket.name }}</a>
                <app-dropdown [label]="'common.more' | t" [iconOnly]="true">
                  <ng-container trigger><app-icon name="more" [size]="18" /></ng-container>
                  <a [routerLink]="['/files', bucket.name]"><app-icon name="folder" [size]="16" />{{ 'files.open' | t }}</a>
                  @if (canWrite(bucket)) {
                    <div class="sep"></div>
                    <button type="button" class="danger" (click)="remove(bucket)"><app-icon name="trash" [size]="16" />{{ 'common.delete' | t }}</button>
                  }
                </app-dropdown>
              </div>
              <div class="stats">
                <span><strong>{{ i18n.bytes(bucket.size) }}</strong>{{ 'common.size' | t }}</span>
                <span><strong>{{ i18n.number(bucket.objects) }}</strong>{{ 'files.objects' | t: { count: bucket.objects } }}</span>
              </div>
              @if (quotaShare(bucket); as share) {
                <div>
                  <div class="progress" [class.warn]="share >= 80" [class.bad]="share >= 100"><span [style.width.%]="share"></span></div>
                  <small class="muted">{{ 'files.quota' | t: { size: i18n.bytes(bucket.details?.quota?.quota ?? 0) } }}</small>
                </div>
              }
              <div class="badges">
                @if (!canWrite(bucket)) {
                  <span class="badge">{{ 'files.readOnly' | t }}</span>
                }
                @if (bucket.details?.versioning) {
                  <span class="badge accent">{{ 'files.versioning' | t }}</span>
                }
                @if (bucket.details?.locking) {
                  <span class="badge warn">{{ 'files.locked' | t }}</span>
                }
              </div>
            </article>
          }
        </div>
      }
    </div>

    <app-modal [open]="creating()" [title]="'files.create.title' | t" (closed)="creating.set(false)">
      <form id="create-bucket" class="field" (ngSubmit)="create()">
        <label for="bucket-name">{{ 'files.create.name' | t }}</label>
        <input id="bucket-name" name="name" class="input mono" autocomplete="off" spellcheck="false" [ngModel]="name()" (ngModelChange)="name.set($event.trim())" [attr.aria-invalid]="showProblem() ? 'true' : null" aria-describedby="bucket-name-help" />
        <span id="bucket-name-help" class="hint" [class.error]="showProblem()">{{ (showProblem() ? 'files.create.invalid' : 'files.create.rules') | t }}</span>
      </form>
      <ng-container footer>
        <button type="button" class="btn" (click)="creating.set(false)">{{ 'common.cancel' | t }}</button>
        <button type="submit" form="create-bucket" class="btn primary" [disabled]="problem() || busy()">{{ 'common.create' | t }}</button>
      </ng-container>
    </app-modal>
  `,
})
export class BucketsPage implements OnInit {
  private readonly access = inject(AccessService);
  private readonly s3 = inject(S3Service);
  private readonly dialogs = inject(DialogService);
  private readonly toasts = inject(ToastService);
  protected readonly i18n = inject(I18n);

  protected readonly buckets = signal<AccountBucket[]>([]);
  protected readonly loading = signal(true);
  protected readonly query = signal('');
  protected readonly creating = signal(false);
  protected readonly busy = signal(false);
  protected readonly name = signal('');
  protected readonly problem = computed(() => bucketNameProblem(this.name()));
  protected readonly showProblem = computed(() => this.name() !== '' && this.problem());
  protected readonly shown = computed(() => {
    const query = this.query().trim().toLowerCase();
    return this.buckets().filter((bucket) => bucket.name.toLowerCase().includes(query)).sort((a, b) => a.name.localeCompare(b.name));
  });

  ngOnInit(): void {
    void this.load();
  }

  protected canWrite(bucket: AccountBucket): boolean {
    return bucket.access?.write !== false;
  }

  /** How much of the limit of the bucket is used, in percent, when it has a limit. */
  protected quotaShare(bucket: AccountBucket): number {
    const limit = bucket.details?.quota?.quota ?? 0;
    return limit > 0 ? Math.min(100, Math.round((bucket.size / limit) * 100)) : 0;
  }

  protected async load(): Promise<void> {
    this.loading.set(true);
    try {
      this.buckets.set((await this.access.account()).Buckets ?? []);
    } catch (error) {
      this.toasts.error(error);
    } finally {
      this.loading.set(false);
    }
  }

  protected openCreate(): void {
    this.name.set('');
    this.creating.set(true);
  }

  protected async create(): Promise<void> {
    if (this.problem()) {
      return;
    }
    this.busy.set(true);
    try {
      await this.s3.createBucket(this.name());
      this.toasts.success(this.i18n.t('files.created', { name: this.name() }));
      this.creating.set(false);
      await this.load();
    } catch (error) {
      this.toasts.error(error);
    } finally {
      this.busy.set(false);
    }
  }

  protected async remove(bucket: AccountBucket): Promise<void> {
    const confirmed = await this.dialogs.confirm({
      title: this.i18n.t('files.delete.title', { name: bucket.name }),
      message: this.i18n.t('files.delete.body'),
      confirm: this.i18n.t('common.delete'),
      cancel: this.i18n.t('common.cancel'),
      danger: true,
      typeToConfirm: bucket.name,
    });
    if (!confirmed) {
      return;
    }
    try {
      await this.s3.deleteBucket(bucket.name);
      this.toasts.success(this.i18n.t('files.deleted', { name: bucket.name }));
      await this.load();
    } catch (error) {
      this.toasts.error(error);
    }
  }
}
