import { ChangeDetectionStrategy, Component, OnInit, computed, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { AdminService, NewCredentials, ServiceAccount } from '../core/admin.service';
import { DialogService } from '../core/dialog.service';
import { I18n, TranslatePipe } from '../core/i18n';
import { SessionService } from '../core/session.service';
import { ToastService } from '../core/toast.service';
import { Dropdown } from '../shared/dropdown';
import { Icon } from '../shared/icon';
import { Modal } from '../shared/modal';

/** How long a new key is valid, in days; null for no end date. */
export const LIFETIMES: { days: number | null; label: 'keys.life.never' | 'keys.life.30' | 'keys.life.90' | 'keys.life.365' }[] = [
  { days: null, label: 'keys.life.never' },
  { days: 30, label: 'keys.life.30' },
  { days: 90, label: 'keys.life.90' },
  { days: 365, label: 'keys.life.365' },
];

/** The moment a key made now with this lifetime ends. */
export function expiryFor(days: number | null, now = new Date()): Date | undefined {
  return days === null ? undefined : new Date(now.getTime() + days * 86_400_000);
}

interface Form {
  owner: string;
  name: string;
  description: string;
  days: number | null;
}

/** The keys programs use to reach the storage for a user, with no password of a person in them. */
@Component({
  selector: 'app-keys-page',
  imports: [Dropdown, FormsModule, Icon, Modal, TranslatePipe],
  changeDetection: ChangeDetectionStrategy.OnPush,
  styles: `
    .key { display: grid; gap: 2px; min-width: 0; }
    .key .sub { color: var(--text-2); font-size: var(--fs-sm); overflow-wrap: anywhere; }
    .muted-cell { color: var(--text-3); }
    .secret { display: grid; gap: var(--s1); }
    .secret .value { display: flex; gap: var(--s2); }
    .secret .value code { flex: 1; min-width: 0; padding: var(--s2) var(--s3); border: 1px solid var(--line); border-radius: var(--r-sm); background: var(--surface-2); overflow-wrap: anywhere; font-family: var(--mono); }
  `,
  template: `
    <div class="page">
      <div class="page-head">
        <div>
          <h1>{{ 'keys.title' | t }}</h1>
          <p>{{ 'keys.subtitle' | t }}</p>
        </div>
        <div class="row">
          <div class="search">
            <app-icon class="ico" name="search" [size]="16" />
            <input class="input" type="search" [placeholder]="'keys.search' | t" [attr.aria-label]="'keys.search' | t" [ngModel]="query()" (ngModelChange)="query.set($event)" />
          </div>
          <button type="button" class="btn primary" (click)="openCreate()"><app-icon name="plus" [size]="16" />{{ 'keys.add' | t }}</button>
        </div>
      </div>

      @if (loading() && rows().length === 0) {
        <span class="skeleton" style="height: 10rem"></span>
      } @else if (rows().length === 0) {
        <div class="card empty">
          <app-icon class="ico-big" name="key" [size]="44" />
          <h3>{{ 'keys.empty.title' | t }}</h3>
          <p>{{ 'keys.empty.body' | t }}</p>
          <button type="button" class="btn primary" (click)="openCreate()"><app-icon name="plus" [size]="16" />{{ 'keys.add' | t }}</button>
        </div>
      } @else {
        <div class="table-wrap">
          <table class="table">
            <thead>
              <tr>
                <th>{{ 'keys.col.key' | t }}</th>
                <th>{{ 'keys.col.owner' | t }}</th>
                <th>{{ 'keys.col.expires' | t }}</th>
                <th>{{ 'common.status' | t }}</th>
                <th class="actions"><span class="sr-only">{{ 'common.actions' | t }}</span></th>
              </tr>
            </thead>
            <tbody>
              @for (row of shown(); track row.accessKey) {
                <tr>
                  <td>
                    <div class="key">
                      <strong>{{ row.name || row.accessKey }}</strong>
                      @if (row.name) {
                        <span class="sub mono">{{ row.accessKey }}</span>
                      }
                      @if (row.description) {
                        <span class="sub">{{ row.description }}</span>
                      }
                    </div>
                  </td>
                  <td>{{ row.parentUser }}</td>
                  <td>
                    @if (hasExpiry(row)) {
                      <span [title]="i18n.date(row.expiration, 'long')">{{ isExpired(row) ? ('keys.expired' | t) : i18n.date(row.expiration) }}</span>
                    } @else {
                      <span class="muted-cell">{{ 'keys.never' | t }}</span>
                    }
                  </td>
                  <td><span class="badge" [class.ok]="row.accountStatus === 'on' && !isExpired(row)" [class.warn]="row.accountStatus !== 'on' || isExpired(row)">{{ (row.accountStatus === 'on' && !isExpired(row) ? 'keys.status.on' : 'keys.status.off') | t }}</span></td>
                  <td class="actions">
                    <app-dropdown [label]="'common.more' | t" [iconOnly]="true" align="end">
                      <ng-container trigger><app-icon name="more" [size]="18" /></ng-container>
                      <button type="button" (click)="copyKey(row)"><app-icon name="copy" [size]="16" />{{ 'keys.copy' | t }}</button>
                      <div class="sep"></div>
                      <button type="button" class="danger" (click)="remove(row)"><app-icon name="trash" [size]="16" />{{ 'common.delete' | t }}</button>
                    </app-dropdown>
                  </td>
                </tr>
              } @empty {
                <tr><td colspan="5" class="muted-cell">{{ 'common.noMatch' | t: { query: query() } }}</td></tr>
              }
            </tbody>
          </table>
        </div>
      }
    </div>

    <app-modal [open]="form() !== null || created() !== null" [title]="created() ? ('keys.created.title' | t) : ('keys.create.title' | t)" [description]="created() ? '' : ('keys.create.desc' | t)" (closed)="close()">
      @if (created(); as credentials) {
        <div class="stack">
          <p class="alert warn"><app-icon name="alert" [size]="18" /><span>{{ 'keys.created.warning' | t }}</span></p>
          <div class="secret">
            <span class="label">{{ 'keys.created.accessKey' | t }}</span>
            <div class="value"><code>{{ credentials.accessKey }}</code><button type="button" class="btn icon" [attr.aria-label]="'keys.copy' | t" (click)="copy(credentials.accessKey)"><app-icon name="copy" [size]="16" /></button></div>
          </div>
          <div class="secret">
            <span class="label">{{ 'keys.created.secretKey' | t }}</span>
            <div class="value"><code>{{ credentials.secretKey }}</code><button type="button" class="btn icon" [attr.aria-label]="'keys.copy' | t" (click)="copy(credentials.secretKey)"><app-icon name="copy" [size]="16" /></button></div>
          </div>
        </div>
      } @else if (form(); as f) {
        <form class="stack" id="key-form" (ngSubmit)="create()">
          <div class="field">
            <label for="key-owner">{{ 'keys.field.owner' | t }}</label>
            <select id="key-owner" name="owner" class="select" [ngModel]="f.owner" (ngModelChange)="patch({ owner: $event })">
              @for (user of owners(); track user) {
                <option [value]="user">{{ user }}</option>
              }
            </select>
          </div>
          <div class="field">
            <label for="key-name">{{ 'keys.field.name' | t }} <span class="muted">({{ 'common.optional' | t }})</span></label>
            <input id="key-name" name="name" class="input" [ngModel]="f.name" (ngModelChange)="patch({ name: $event })" autocomplete="off" />
            <span class="hint">{{ 'keys.field.nameHint' | t }}</span>
          </div>
          <div class="field">
            <label for="key-desc">{{ 'keys.field.description' | t }} <span class="muted">({{ 'common.optional' | t }})</span></label>
            <input id="key-desc" name="description" class="input" [ngModel]="f.description" (ngModelChange)="patch({ description: $event })" autocomplete="off" />
          </div>
          <div class="field">
            <label for="key-life">{{ 'keys.field.expires' | t }}</label>
            <select id="key-life" name="life" class="select" [ngModel]="f.days" (ngModelChange)="patch({ days: $event })">
              @for (life of lifetimes; track life.label) {
                <option [ngValue]="life.days">{{ life.label | t }}</option>
              }
            </select>
          </div>
        </form>
      }
      <ng-container footer>
        @if (created()) {
          <button type="button" class="btn primary" (click)="close()">{{ 'keys.created.saved' | t }}</button>
        } @else {
          <button type="button" class="btn" (click)="close()">{{ 'common.cancel' | t }}</button>
          <button type="submit" form="key-form" class="btn primary" [disabled]="busy() || !form()?.owner">
            @if (busy()) {
              <span class="spinner"></span>
            }
            {{ 'common.create' | t }}
          </button>
        }
      </ng-container>
    </app-modal>
  `,
})
export class KeysPage implements OnInit {
  private readonly admin = inject(AdminService);
  private readonly session = inject(SessionService);
  private readonly toasts = inject(ToastService);
  private readonly dialogs = inject(DialogService);
  protected readonly i18n = inject(I18n);

  protected readonly lifetimes = LIFETIMES;
  protected readonly rows = signal<ServiceAccount[]>([]);
  protected readonly owners = signal<string[]>([]);
  protected readonly loading = signal(true);
  protected readonly query = signal('');
  protected readonly form = signal<Form | null>(null);
  protected readonly created = signal<NewCredentials | null>(null);
  protected readonly busy = signal(false);

  protected readonly shown = computed(() => {
    const query = this.query().trim().toLowerCase();
    return query ? this.rows().filter((row) => `${row.name ?? ''} ${row.accessKey} ${row.parentUser} ${row.description ?? ''}`.toLowerCase().includes(query)) : this.rows();
  });

  ngOnInit(): void {
    void this.load();
  }

  protected hasExpiry(row: ServiceAccount): boolean {
    return !!row.expiration && new Date(row.expiration).getUTCFullYear() > 1971;
  }

  protected isExpired(row: ServiceAccount): boolean {
    return this.hasExpiry(row) && new Date(row.expiration as string).getTime() < Date.now();
  }

  /** The keys of every user, and the ones of the person who is signed in. */
  protected async load(): Promise<void> {
    this.loading.set(true);
    try {
      const users = Object.keys((await this.admin.users()) ?? {});
      const owners = [...new Set([this.session.accessKey(), ...users].filter(Boolean))];
      const lists = await Promise.all(owners.map((owner) => this.admin.serviceAccounts(owner)));
      const seen = new Set<string>();
      this.rows.set(lists.flat().filter((account) => !seen.has(account.accessKey) && !!seen.add(account.accessKey)).sort((a, b) => (a.name || a.accessKey).localeCompare(b.name || b.accessKey)));
      this.owners.set(owners);
    } catch (error) {
      this.toasts.error(error);
    } finally {
      this.loading.set(false);
    }
  }

  protected patch(change: Partial<Form>): void {
    this.form.update((form) => (form ? { ...form, ...change } : form));
  }

  protected openCreate(): void {
    this.form.set({ owner: this.session.accessKey() || (this.owners()[0] ?? ''), name: '', description: '', days: 365 });
  }

  protected close(): void {
    this.form.set(null);
    this.created.set(null);
  }

  protected async create(): Promise<void> {
    const form = this.form();
    if (!form?.owner) {
      return;
    }
    this.busy.set(true);
    try {
      const credentials = await this.admin.addServiceAccount(form.owner, form.name.trim(), form.description.trim(), expiryFor(form.days));
      this.form.set(null);
      this.created.set(credentials);
    } catch (error) {
      this.toasts.error(error);
    } finally {
      this.busy.set(false);
      await this.load();
    }
  }

  protected async copy(text: string): Promise<void> {
    try {
      await navigator.clipboard.writeText(text);
      this.toasts.success(this.i18n.t('keys.copied'));
    } catch {
      // The text is on the screen to select.
    }
  }

  protected copyKey(row: ServiceAccount): Promise<void> {
    return this.copy(row.accessKey);
  }

  protected async remove(row: ServiceAccount): Promise<void> {
    const confirmed = await this.dialogs.confirm({
      title: this.i18n.t('keys.delete.title'),
      message: this.i18n.t('keys.delete.body', { key: row.name || row.accessKey }),
      confirm: this.i18n.t('common.delete'),
      cancel: this.i18n.t('common.cancel'),
      danger: true,
    });
    if (!confirmed) {
      return;
    }
    try {
      await this.admin.removeServiceAccount(row.accessKey);
      this.toasts.success(this.i18n.t('keys.deleted'));
    } catch (error) {
      this.toasts.error(error);
    }
    await this.load();
  }
}
