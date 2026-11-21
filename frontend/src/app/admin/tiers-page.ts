import { ChangeDetectionStrategy, Component, OnInit, computed, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { AdminService, TierBackend, TierConfig, TierForm, TierKind, tierConfig } from '../core/admin.service';
import { DialogService } from '../core/dialog.service';
import { I18n, MessageKey, TranslatePipe } from '../core/i18n';
import { ToastService } from '../core/toast.service';
import { Dropdown } from '../shared/dropdown';
import { Icon } from '../shared/icon';
import { Modal } from '../shared/modal';

const EMPTY: TierForm = { kind: 's3', name: '', endpoint: '', accessKey: '', secretKey: '', accountName: '', accountKey: '', credentials: '', bucket: '', prefix: '', region: '', storageClass: '' };

export const TIER_KINDS: TierKind[] = ['s3', 'azure', 'gcs'];

/** The settings of a tier, under the key of its type. */
export function backendOf(tier: TierConfig): TierBackend | undefined {
  return tier.S3 ?? tier.Azure ?? tier.GCS;
}

/** The place a tier points at: the endpoint and the bucket, or only the bucket for a cloud with a fixed address. */
export function placeOf(tier: TierConfig): string {
  const backend = backendOf(tier);
  const place = [backend?.Endpoint, backend?.Bucket].filter(Boolean).join(' / ');
  return place || '–';
}

/** The kind of a tier as the server names it (`s3`, `azure`, `gcs`), whatever the case. */
export function kindOf(tier: TierConfig): TierKind {
  const type = (tier.Type ?? '').toLowerCase();
  return type === 'azure' || type === 'gcs' ? type : 's3';
}

/** The rule for the name of a tier. */
export function tierNameProblem(name: string): boolean {
  return !/^[A-Z0-9_-]+$/.test(name);
}

/** Other storage that lifecycle rules move old data to. */
@Component({
  selector: 'app-tiers-page',
  imports: [Dropdown, FormsModule, Icon, Modal, TranslatePipe],
  changeDetection: ChangeDetectionStrategy.OnPush,
  styles: `
    .tier { display: grid; gap: var(--s3); align-content: start; }
    .top { display: flex; align-items: center; gap: var(--s3); }
    .top .icon { display: grid; place-items: center; width: 2.5rem; height: 2.5rem; border-radius: var(--r-sm); background: var(--accent-soft); color: var(--accent); flex: none; }
    .top .name { flex: 1; min-width: 0; font-weight: 600; font-size: var(--fs-lg); overflow-wrap: anywhere; }
    .where { color: var(--text-2); overflow-wrap: anywhere; }
    .kinds { display: grid; gap: var(--s2); }
    label.kind { display: grid; grid-template-columns: auto 1fr; gap: 0 var(--s3); padding: var(--s3); border: 1px solid var(--line); border-radius: var(--r-sm); cursor: pointer; }
    label.kind:has(input:checked) { border-color: var(--accent); background: var(--accent-soft); }
    label.kind .desc { grid-column: 2; color: var(--text-2); font-size: var(--fs-sm); }
    details summary { cursor: pointer; color: var(--text-2); font-weight: 500; }
    details[open] summary { margin-bottom: var(--s3); }
  `,
  template: `
    <div class="page">
      <div class="page-head">
        <div>
          <h1>{{ 'tier.title' | t }}</h1>
          <p>{{ 'tier.subtitle' | t }}</p>
        </div>
        <button type="button" class="btn primary" (click)="openCreate()"><app-icon name="plus" [size]="16" />{{ 'tier.add' | t }}</button>
      </div>

      @if (loading() && tiers().length === 0) {
        <div class="grid cols-3"><span class="skeleton" style="height: 8rem"></span><span class="skeleton" style="height: 8rem"></span></div>
      } @else if (tiers().length === 0) {
        <div class="card empty">
          <app-icon class="ico-big" name="cloud" [size]="44" />
          <h3>{{ 'tier.empty.title' | t }}</h3>
          <p>{{ 'tier.empty.body' | t }}</p>
          <button type="button" class="btn primary" (click)="openCreate()"><app-icon name="plus" [size]="16" />{{ 'tier.add' | t }}</button>
        </div>
      } @else {
        <div class="grid cols-3">
          @for (tier of tiers(); track tier.Name) {
            <article class="card tier">
              <div class="top">
                <span class="icon"><app-icon name="cloud" [size]="20" /></span>
                <span class="name mono">{{ tier.Name }}</span>
                <app-dropdown [label]="'common.more' | t" [iconOnly]="true" align="end">
                  <ng-container trigger><app-icon name="more" [size]="18" /></ng-container>
                  <button type="button" (click)="check(tier)"><app-icon name="pulse" [size]="16" />{{ 'tier.check' | t }}</button>
                  <div class="sep"></div>
                  <button type="button" class="danger" (click)="remove(tier)"><app-icon name="trash" [size]="16" />{{ 'common.delete' | t }}</button>
                </app-dropdown>
              </div>
              <div class="row tight"><span class="badge accent">{{ kindLabel(tier) }}</span></div>
              <div class="where">
                <div>{{ place(tier) }}</div>
                @if (backend(tier)?.Prefix) {
                  <div>{{ 'tier.folder' | t: { prefix: backend(tier)?.Prefix ?? '' } }}</div>
                }
              </div>
              <div>
                <button type="button" class="btn sm" (click)="check(tier)" [disabled]="checking() === tier.Name">
                  @if (checking() === tier.Name) {
                    <span class="spinner"></span>
                  }
                  {{ (checking() === tier.Name ? 'tier.checking' : 'tier.check') | t }}
                </button>
              </div>
            </article>
          }
        </div>
      }
    </div>

    <app-modal [wide]="true" [open]="open()" [title]="'tier.create.title' | t" [description]="'tier.create.desc' | t" (closed)="open.set(false)">
      <form class="stack" id="tier-form" (ngSubmit)="add()">
        <div class="field">
          <span class="label">{{ 'tier.field.type' | t }}</span>
          <div class="kinds" role="radiogroup" [attr.aria-label]="'tier.field.type' | t">
            @for (kind of kinds; track kind) {
              <label class="kind">
                <input type="radio" name="kind" [checked]="form().kind === kind" (change)="patch({ kind })" />
                <strong>{{ kindName(kind) }}</strong>
                <span class="desc">{{ kindDescription(kind) }}</span>
              </label>
            }
          </div>
        </div>
        <div class="field">
          <label for="tier-name">{{ 'tier.field.name' | t }}</label>
          <input id="tier-name" name="name" class="input mono" [ngModel]="form().name" (ngModelChange)="patch({ name: $event.toUpperCase() })" autocomplete="off" spellcheck="false" required />
          <span class="hint" [class.error]="nameError()">{{ nameError() || ('tier.field.nameHint' | t) }}</span>
        </div>
        @if (form().kind !== 'azure' && form().kind !== 'gcs') {
          <div class="field">
            <label for="tier-endpoint">{{ 'tier.field.endpoint' | t }}</label>
            <input id="tier-endpoint" name="endpoint" class="input mono" [ngModel]="form().endpoint" (ngModelChange)="patch({ endpoint: $event })" placeholder="https://s3.amazonaws.com" autocomplete="off" spellcheck="false" />
          </div>
        }
        <div class="field">
          <label for="tier-bucket">{{ (form().kind === 'azure' ? 'tier.field.bucketAzure' : 'tier.field.bucket') | t }}</label>
          <input id="tier-bucket" name="bucket" class="input" [ngModel]="form().bucket" (ngModelChange)="patch({ bucket: $event })" autocomplete="off" spellcheck="false" required />
          <span class="hint">{{ 'tier.field.bucketHint' | t }}</span>
        </div>
        @if (form().kind === 's3') {
          <div class="grid cols-2">
            <div class="field">
              <label for="tier-access">{{ 'tier.field.accessKey' | t }}</label>
              <input id="tier-access" name="accessKey" class="input mono" [ngModel]="form().accessKey" (ngModelChange)="patch({ accessKey: $event })" autocomplete="off" spellcheck="false" />
            </div>
            <div class="field">
              <label for="tier-secret">{{ 'tier.field.secretKey' | t }}</label>
              <input id="tier-secret" name="secretKey" type="password" class="input mono" [ngModel]="form().secretKey" (ngModelChange)="patch({ secretKey: $event })" autocomplete="new-password" />
            </div>
          </div>
        } @else if (form().kind === 'azure') {
          <div class="grid cols-2">
            <div class="field">
              <label for="tier-account">{{ 'tier.field.accountName' | t }}</label>
              <input id="tier-account" name="accountName" class="input" [ngModel]="form().accountName" (ngModelChange)="patch({ accountName: $event })" autocomplete="off" spellcheck="false" />
            </div>
            <div class="field">
              <label for="tier-account-key">{{ 'tier.field.accountKey' | t }}</label>
              <input id="tier-account-key" name="accountKey" type="password" class="input mono" [ngModel]="form().accountKey" (ngModelChange)="patch({ accountKey: $event })" autocomplete="new-password" />
            </div>
          </div>
        } @else {
          <div class="field">
            <label for="tier-credentials">{{ 'tier.field.credentials' | t }}</label>
            <textarea id="tier-credentials" name="credentials" class="textarea code" rows="5" spellcheck="false" [ngModel]="form().credentials" (ngModelChange)="patch({ credentials: $event })"></textarea>
            <span class="hint">{{ 'tier.field.credentialsHint' | t }}</span>
          </div>
        }
        <details>
          <summary>{{ 'tier.more' | t }}</summary>
          <div class="stack">
            <div class="field">
              <label for="tier-prefix">{{ 'tier.field.prefix' | t }}</label>
              <input id="tier-prefix" name="prefix" class="input mono" [ngModel]="form().prefix" (ngModelChange)="patch({ prefix: $event })" autocomplete="off" spellcheck="false" />
              <span class="hint">{{ 'tier.field.prefixHint' | t }}</span>
            </div>
            @if (form().kind === 's3') {
              <div class="grid cols-2">
                <div class="field">
                  <label for="tier-region">{{ 'tier.field.region' | t }}</label>
                  <input id="tier-region" name="region" class="input" [ngModel]="form().region" (ngModelChange)="patch({ region: $event })" autocomplete="off" />
                </div>
                <div class="field">
                  <label for="tier-class">{{ 'tier.field.storageClass' | t }}</label>
                  <input id="tier-class" name="storageClass" class="input" [ngModel]="form().storageClass" (ngModelChange)="patch({ storageClass: $event })" autocomplete="off" />
                  <span class="hint">{{ 'tier.field.storageClassHint' | t }}</span>
                </div>
              </div>
            }
          </div>
        </details>
        @if (problem()) {
          <p class="alert bad" role="alert"><app-icon name="alert" [size]="18" /><span>{{ problem() }}</span></p>
        }
      </form>
      <ng-container footer>
        <button type="button" class="btn" (click)="open.set(false)">{{ 'common.cancel' | t }}</button>
        <button type="submit" form="tier-form" class="btn primary" [disabled]="busy() || !valid()">
          @if (busy()) {
            <span class="spinner"></span>
          }
          {{ 'common.add' | t }}
        </button>
      </ng-container>
    </app-modal>
  `,
})
export class TiersPage implements OnInit {
  private readonly admin = inject(AdminService);
  private readonly toasts = inject(ToastService);
  private readonly dialogs = inject(DialogService);
  protected readonly i18n = inject(I18n);

  protected readonly kinds = TIER_KINDS;
  protected readonly tiers = signal<TierConfig[]>([]);
  protected readonly loading = signal(true);
  protected readonly open = signal(false);
  protected readonly busy = signal(false);
  protected readonly problem = signal('');
  protected readonly checking = signal('');
  protected readonly form = signal<TierForm>({ ...EMPTY });
  protected readonly place = placeOf;
  protected readonly backend = backendOf;

  protected readonly nameError = computed(() => {
    const name = this.form().name;
    if (name === '') {
      return '';
    }
    if (tierNameProblem(name)) {
      return this.i18n.t('tier.err.name');
    }
    return this.tiers().some((tier) => tier.Name === name) ? this.i18n.t('tier.err.nameTaken') : '';
  });
  protected readonly valid = computed(() => {
    const form = this.form();
    return form.name !== '' && !this.nameError() && form.bucket.trim() !== '';
  });

  ngOnInit(): void {
    void this.load();
  }

  protected kindName(kind: TierKind): string {
    return this.i18n.t(`tier.kind.${kind}` as MessageKey);
  }

  protected kindDescription(kind: TierKind): string {
    return this.i18n.t(`tier.kind.${kind}.desc` as MessageKey);
  }

  protected kindLabel(tier: TierConfig): string {
    return this.i18n.t(`tier.kind.${kindOf(tier)}` as MessageKey);
  }

  protected patch(change: Partial<TierForm>): void {
    this.form.update((form) => ({ ...form, ...change }));
  }

  protected openCreate(): void {
    this.form.set({ ...EMPTY });
    this.problem.set('');
    this.open.set(true);
  }

  protected async load(): Promise<void> {
    this.loading.set(true);
    try {
      this.tiers.set(((await this.admin.tiers()) ?? []).sort((a, b) => a.Name.localeCompare(b.Name)));
    } catch (error) {
      this.toasts.error(error);
    } finally {
      this.loading.set(false);
    }
  }

  protected async add(): Promise<void> {
    if (!this.valid()) {
      return;
    }
    this.busy.set(true);
    this.problem.set('');
    try {
      const form = this.form();
      await this.admin.addTier(tierConfig({ ...form, name: form.name.trim() }));
      this.toasts.success(this.i18n.t('tier.added', { name: form.name.trim() }));
      this.open.set(false);
      await this.load();
    } catch (error) {
      this.problem.set(error instanceof Error ? error.message : String(error));
    } finally {
      this.busy.set(false);
    }
  }

  protected async check(tier: TierConfig): Promise<void> {
    this.checking.set(tier.Name);
    try {
      await this.admin.verifyTier(tier.Name);
      this.toasts.success(this.i18n.t('tier.reachable', { name: tier.Name }));
    } catch (error) {
      this.toasts.error(this.i18n.t('tier.unreachable', { name: tier.Name, reason: error instanceof Error ? error.message : String(error) }));
    } finally {
      this.checking.set('');
    }
  }

  protected async remove(tier: TierConfig): Promise<void> {
    const confirmed = await this.dialogs.confirm({
      title: this.i18n.t('tier.delete.title', { name: tier.Name }),
      message: this.i18n.t('tier.delete.body'),
      confirm: this.i18n.t('common.delete'),
      cancel: this.i18n.t('common.cancel'),
      danger: true,
    });
    if (!confirmed) {
      return;
    }
    try {
      await this.admin.removeTier(tier.Name);
      this.toasts.success(this.i18n.t('tier.deleted', { name: tier.Name }));
      await this.load();
    } catch (error) {
      this.toasts.error(error);
    }
  }
}
