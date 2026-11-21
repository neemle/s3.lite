import { ChangeDetectionStrategy, Component, OnInit, computed, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { RouterLink } from '@angular/router';
import { AdminService, DataUsage } from '../core/admin.service';
import { DialogService } from '../core/dialog.service';
import { I18n, TranslatePipe } from '../core/i18n';
import { S3Service } from '../core/s3.service';
import { ToastService } from '../core/toast.service';
import { Dropdown } from '../shared/dropdown';
import { Icon } from '../shared/icon';
import { Modal } from '../shared/modal';

export const QUOTA_UNITS = [
  { label: 'unit.MiB', factor: 1024 ** 2 },
  { label: 'unit.GiB', factor: 1024 ** 3 },
  { label: 'unit.TiB', factor: 1024 ** 4 },
] as const;

/** A limit in bytes as an amount and the biggest unit that divides it without a remainder. */
export function splitQuota(bytes: number): { amount: number; unit: number } {
  for (let index = QUOTA_UNITS.length - 1; index >= 0; index--) {
    if (bytes >= QUOTA_UNITS[index].factor && bytes % QUOTA_UNITS[index].factor === 0) {
      return { amount: bytes / QUOTA_UNITS[index].factor, unit: index };
    }
  }
  return { amount: Math.max(1, Math.round(bytes / QUOTA_UNITS[1].factor)), unit: 1 };
}

interface Row {
  name: string;
  created: Date | null;
  size: number;
  objects: number;
  quota: number;
}

interface QuotaForm {
  name: string;
  limited: boolean;
  amount: number;
  unit: number;
}

/** All the buckets of the storage with how much each holds, and the limit on their size. */
@Component({
  selector: 'app-admin-buckets-page',
  imports: [Dropdown, FormsModule, Icon, Modal, RouterLink, TranslatePipe],
  changeDetection: ChangeDetectionStrategy.OnPush,
  styles: `
    .name { display: flex; align-items: center; gap: var(--s3); }
    .icon { display: grid; place-items: center; width: 2rem; height: 2rem; border-radius: var(--r-sm); background: var(--accent-soft); color: var(--accent); flex: none; }
    .quota { display: grid; gap: 4px; min-width: 9rem; }
    .quota small { color: var(--text-2); }
    .muted-cell { color: var(--text-3); }
    .amount { display: flex; gap: var(--s2); }
    .amount .input { flex: 1; min-width: 0; }
    .amount .select { width: 6rem; }
    .choices { display: grid; gap: var(--s2); }
    label.inline { display: flex; align-items: center; gap: var(--s2); cursor: pointer; }
    .total { color: var(--text-2); }
  `,
  template: `
    <div class="page">
      <div class="page-head">
        <div>
          <h1>{{ 'bk.title' | t }}</h1>
          <p>{{ 'bk.subtitle' | t }}</p>
        </div>
        <div class="row">
          <div class="search">
            <app-icon class="ico" name="search" [size]="16" />
            <input class="input" type="search" [placeholder]="'bk.search' | t" [attr.aria-label]="'bk.search' | t" [ngModel]="query()" (ngModelChange)="query.set($event)" />
          </div>
        </div>
      </div>

      @if (loading() && rows().length === 0) {
        <span class="skeleton" style="height: 12rem"></span>
      } @else if (rows().length === 0) {
        <div class="card empty">
          <app-icon class="ico-big" name="bucket" [size]="44" />
          <h3>{{ 'bk.empty.title' | t }}</h3>
          <p>{{ 'bk.empty.body' | t }}</p>
        </div>
      } @else {
        <p class="total">{{ 'bk.total' | t: { count: rows().length } }}</p>
        <div class="table-wrap">
          <table class="table">
            <thead>
              <tr>
                <th>{{ 'bk.col.name' | t }}</th>
                <th class="num">{{ 'bk.col.size' | t }}</th>
                <th class="num">{{ 'bk.col.objects' | t }}</th>
                <th>{{ 'bk.col.quota' | t }}</th>
                <th>{{ 'bk.col.created' | t }}</th>
                <th class="actions"><span class="sr-only">{{ 'common.actions' | t }}</span></th>
              </tr>
            </thead>
            <tbody>
              @for (row of shown(); track row.name) {
                <tr>
                  <td>
                    <div class="name">
                      <span class="icon" aria-hidden="true"><app-icon name="bucket" [size]="16" /></span>
                      <a class="link" [routerLink]="['/files', row.name]"><strong>{{ row.name }}</strong></a>
                    </div>
                  </td>
                  <td class="num">{{ i18n.bytes(row.size) }}</td>
                  <td class="num">{{ i18n.number(row.objects) }}</td>
                  <td>
                    @if (row.quota > 0) {
                      <div class="quota" [title]="row.size >= row.quota ? ('bk.quotaFull' | t) : ''">
                        <div class="progress" [class.warn]="share(row) >= 80 && share(row) < 100" [class.bad]="share(row) >= 100"><span [style.width.%]="share(row)"></span></div>
                        <small>{{ 'bk.quotaUse' | t: { used: i18n.bytes(row.size), limit: i18n.bytes(row.quota) } }}</small>
                      </div>
                    } @else {
                      <span class="muted-cell">{{ 'bk.noLimit' | t }}</span>
                    }
                  </td>
                  <td [title]="i18n.date(row.created, 'long')">{{ i18n.ago(row.created) }}</td>
                  <td class="actions">
                    <app-dropdown [label]="'common.more' | t" [iconOnly]="true" align="end">
                      <ng-container trigger><app-icon name="more" [size]="18" /></ng-container>
                      <a [routerLink]="['/files', row.name]"><app-icon name="folder" [size]="16" />{{ 'bk.open' | t }}</a>
                      <button type="button" (click)="openQuota(row)"><app-icon name="gauge" [size]="16" />{{ 'bk.setQuota' | t }}</button>
                      <div class="sep"></div>
                      <button type="button" class="danger" (click)="remove(row)"><app-icon name="trash" [size]="16" />{{ 'bk.delete' | t }}</button>
                    </app-dropdown>
                  </td>
                </tr>
              } @empty {
                <tr><td colspan="6" class="muted-cell">{{ 'common.noMatch' | t: { query: query() } }}</td></tr>
              }
            </tbody>
          </table>
        </div>
      }
    </div>

    <app-modal [open]="form() !== null" [title]="'bk.quota.title' | t: { name: form()?.name ?? '' }" [description]="'bk.quota.desc' | t" (closed)="form.set(null)">
      @if (form(); as f) {
        <form class="stack" id="quota-form" (ngSubmit)="saveQuota()">
          <div class="choices" role="radiogroup">
            <label class="inline"><input type="radio" name="limited" [checked]="!f.limited" (change)="patch({ limited: false })" />{{ 'bk.quota.none' | t }}</label>
            <label class="inline"><input type="radio" name="limited" [checked]="f.limited" (change)="patch({ limited: true })" />{{ 'bk.quota.limit' | t }}</label>
          </div>
          @if (f.limited) {
            <div class="amount">
              <input name="amount" type="number" min="1" class="input" [attr.aria-label]="'bk.quota.amount' | t" [ngModel]="f.amount" (ngModelChange)="patch({ amount: +$event })" />
              <select name="unit" class="select" [attr.aria-label]="'bk.quota.unit' | t" [ngModel]="f.unit" (ngModelChange)="patch({ unit: +$event })">
                @for (unit of units; track unit.label; let index = $index) {
                  <option [ngValue]="index">{{ unit.label | t }}</option>
                }
              </select>
            </div>
          }
        </form>
      }
      <ng-container footer>
        <button type="button" class="btn" (click)="form.set(null)">{{ 'common.cancel' | t }}</button>
        <button type="submit" form="quota-form" class="btn primary" [disabled]="busy() || !validQuota()">
          @if (busy()) {
            <span class="spinner"></span>
          }
          {{ 'common.save' | t }}
        </button>
      </ng-container>
    </app-modal>
  `,
})
export class AdminBucketsPage implements OnInit {
  private readonly admin = inject(AdminService);
  private readonly s3 = inject(S3Service);
  private readonly toasts = inject(ToastService);
  private readonly dialogs = inject(DialogService);
  protected readonly i18n = inject(I18n);

  protected readonly units = QUOTA_UNITS;
  protected readonly rows = signal<Row[]>([]);
  protected readonly loading = signal(true);
  protected readonly query = signal('');
  protected readonly form = signal<QuotaForm | null>(null);
  protected readonly busy = signal(false);

  protected readonly shown = computed(() => {
    const query = this.query().trim().toLowerCase();
    return query ? this.rows().filter((row) => row.name.toLowerCase().includes(query)) : this.rows();
  });
  protected readonly validQuota = computed(() => {
    const form = this.form();
    return !!form && (!form.limited || (Number.isFinite(form.amount) && form.amount >= 1));
  });

  ngOnInit(): void {
    void this.load();
  }

  protected share(row: Row): number {
    return row.quota > 0 ? Math.min(100, Math.round((row.size / row.quota) * 100)) : 0;
  }

  protected async load(): Promise<void> {
    this.loading.set(true);
    try {
      const [buckets, usage] = await Promise.all([this.s3.listBuckets(), this.admin.usage().catch(() => null as DataUsage | null)]);
      const quotas = await Promise.all(buckets.map((bucket) => this.admin.bucketQuota(bucket.name).catch(() => 0)));
      this.rows.set(
        buckets
          .map((bucket, index) => ({
            name: bucket.name,
            created: bucket.created,
            size: usage?.bucketsUsageInfo?.[bucket.name]?.size ?? usage?.bucketsSizes?.[bucket.name] ?? 0,
            objects: usage?.bucketsUsageInfo?.[bucket.name]?.objectsCount ?? 0,
            quota: quotas[index],
          }))
          .sort((a, b) => b.size - a.size || a.name.localeCompare(b.name)),
      );
    } catch (error) {
      this.toasts.error(error);
    } finally {
      this.loading.set(false);
    }
  }

  protected patch(change: Partial<QuotaForm>): void {
    this.form.update((form) => (form ? { ...form, ...change } : form));
  }

  protected openQuota(row: Row): void {
    const split = row.quota > 0 ? splitQuota(row.quota) : { amount: 10, unit: 1 };
    this.form.set({ name: row.name, limited: row.quota > 0, amount: split.amount, unit: split.unit });
  }

  protected async saveQuota(): Promise<void> {
    const form = this.form();
    if (!form || !this.validQuota()) {
      return;
    }
    this.busy.set(true);
    try {
      await this.admin.setBucketQuota(form.name, form.limited ? Math.round(form.amount * QUOTA_UNITS[form.unit].factor) : 0);
      this.toasts.success(this.i18n.t(form.limited ? 'bk.quota.saved' : 'bk.quota.cleared', { name: form.name }));
      this.form.set(null);
      await this.load();
    } catch (error) {
      this.toasts.error(error);
    } finally {
      this.busy.set(false);
    }
  }

  protected async remove(row: Row): Promise<void> {
    const confirmed = await this.dialogs.confirm({
      title: this.i18n.t('bk.delete.title', { name: row.name }),
      message: this.i18n.t('bk.delete.body'),
      confirm: this.i18n.t('common.delete'),
      cancel: this.i18n.t('common.cancel'),
      danger: true,
      typeToConfirm: row.name,
    });
    if (!confirmed) {
      return;
    }
    try {
      await this.s3.deleteBucket(row.name);
      this.toasts.success(this.i18n.t('bk.deleted', { name: row.name }));
    } catch (error) {
      this.toasts.error(error);
    }
    await this.load();
  }
}
