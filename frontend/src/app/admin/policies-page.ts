import { ChangeDetectionStrategy, Component, OnInit, computed, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { AdminService } from '../core/admin.service';
import { DialogService } from '../core/dialog.service';
import { I18n, MessageKey, TranslatePipe } from '../core/i18n';
import { S3Service } from '../core/s3.service';
import { ToastService } from '../core/toast.service';
import { Dropdown } from '../shared/dropdown';
import { Icon } from '../shared/icon';
import { Modal } from '../shared/modal';
import { PickList } from '../shared/pick-list';
import { BUILTIN_POLICIES, policyDescription, policyLabel } from './policy-labels';
import { ACCESS_LEVELS, AccessLevel, PolicySettings, buildPolicy, cleanPrefix, parsePolicyText, policyNameProblem, readPolicy } from './policy-builder';

interface PolicyRow {
  name: string;
  builtin: boolean;
  document: unknown;
  settings: PolicySettings | null;
}

interface Form {
  mode: 'create' | 'edit' | 'view';
  name: string;
  tab: 'simple' | 'advanced';
  settings: PolicySettings;
  /** The text of the advanced tab. */
  text: string;
  /** The rules cannot be shown in the simple tab. */
  detailed: boolean;
}

const START: PolicySettings = { level: 'readwrite', scope: 'all', buckets: [], prefix: '' };

/** The permission sets: what the storage comes with, and the ones an administrator makes in a few clicks or as text. */
@Component({
  selector: 'app-policies-page',
  imports: [Dropdown, FormsModule, Icon, Modal, PickList, TranslatePipe],
  changeDetection: ChangeDetectionStrategy.OnPush,
  styles: `
    .name { display: flex; align-items: center; gap: var(--s3); }
    .icon { display: grid; place-items: center; width: 2rem; height: 2rem; border-radius: var(--r-sm); background: var(--accent-soft); color: var(--accent); flex: none; }
    .sub { color: var(--text-2); font-size: var(--fs-sm); }
    .levels { display: grid; gap: var(--s2); }
    label.level { display: grid; grid-template-columns: auto 1fr; gap: 0 var(--s3); padding: var(--s3); border: 1px solid var(--line); border-radius: var(--r-sm); cursor: pointer; }
    label.level:has(input:checked) { border-color: var(--accent); background: var(--accent-soft); }
    label.level span.desc { grid-column: 2; color: var(--text-2); font-size: var(--fs-sm); }
    label.level strong { font-weight: 600; }
    .scope { display: grid; gap: var(--s2); }
    label.inline { display: flex; align-items: center; gap: var(--s2); cursor: pointer; }
    textarea.code { min-height: 16rem; }
  `,
  template: `
    <div class="page">
      <div class="page-head">
        <div>
          <h1>{{ 'pol.title' | t }}</h1>
          <p>{{ 'pol.subtitle' | t }}</p>
        </div>
        <div class="row">
          <div class="search">
            <app-icon class="ico" name="search" [size]="16" />
            <input class="input" type="search" [placeholder]="'pol.search' | t" [attr.aria-label]="'pol.search' | t" [ngModel]="query()" (ngModelChange)="query.set($event)" />
          </div>
          <button type="button" class="btn primary" (click)="openCreate()"><app-icon name="plus" [size]="16" />{{ 'pol.add' | t }}</button>
        </div>
      </div>

      @if (loading() && rows().length === 0) {
        <span class="skeleton" style="height: 12rem"></span>
      } @else {
        <div class="table-wrap">
          <table class="table">
            <thead>
              <tr>
                <th>{{ 'pol.col.name' | t }}</th>
                <th>{{ 'pol.col.what' | t }}</th>
                <th>{{ 'pol.col.kind' | t }}</th>
                <th class="actions"><span class="sr-only">{{ 'common.actions' | t }}</span></th>
              </tr>
            </thead>
            <tbody>
              @for (row of shown(); track row.name) {
                <tr>
                  <td>
                    <div class="name">
                      <span class="icon" aria-hidden="true"><app-icon name="shield" [size]="16" /></span>
                      <div>
                        <button type="button" class="link" (click)="open(row)"><strong>{{ label(row.name) }}</strong></button>
                        @if (label(row.name) !== row.name) {
                          <div class="sub mono">{{ row.name }}</div>
                        }
                      </div>
                    </div>
                  </td>
                  <td>{{ summary(row) }}</td>
                  <td><span class="badge" [class.accent]="!row.builtin">{{ (row.builtin ? 'pol.kind.builtin' : 'pol.kind.custom') | t }}</span></td>
                  <td class="actions">
                    <app-dropdown [label]="'common.more' | t" [iconOnly]="true" align="end">
                      <ng-container trigger><app-icon name="more" [size]="18" /></ng-container>
                      <button type="button" (click)="open(row)"><app-icon [name]="row.builtin ? 'eye' : 'pencil'" [size]="16" />{{ (row.builtin ? 'pol.view' : 'pol.edit') | t }}</button>
                      @if (!row.builtin) {
                        <div class="sep"></div>
                        <button type="button" class="danger" (click)="remove(row)"><app-icon name="trash" [size]="16" />{{ 'common.delete' | t }}</button>
                      }
                    </app-dropdown>
                  </td>
                </tr>
              } @empty {
                <tr><td colspan="4" class="muted">{{ 'common.noMatch' | t: { query: query() } }}</td></tr>
              }
            </tbody>
          </table>
        </div>
      }
    </div>

    <app-modal [wide]="true" [open]="form() !== null" [title]="title()" [description]="form()?.mode === 'create' ? ('pol.create.desc' | t) : ''" (closed)="form.set(null)">
      @if (form(); as f) {
        <form class="stack" id="policy-form" (ngSubmit)="save()">
          @if (f.mode === 'view') {
            <p class="alert"><app-icon name="info" [size]="18" /><span>{{ 'pol.builtin.note' | t }}</span></p>
          }
          @if (f.mode === 'create') {
            <div class="field">
              <label for="policy-name">{{ 'pol.field.name' | t }}</label>
              <input id="policy-name" name="name" class="input" [ngModel]="f.name" (ngModelChange)="patch({ name: $event })" autocomplete="off" autocapitalize="off" spellcheck="false" required />
              <span class="hint" [class.error]="nameError()">{{ nameError() || ('pol.field.nameHint' | t) }}</span>
            </div>
          }

          @if (f.mode !== 'view') {
            <div class="tabs" role="tablist">
              <button type="button" role="tab" [attr.aria-selected]="f.tab === 'simple'" (click)="show('simple')" [disabled]="f.detailed">{{ 'pol.tab.simple' | t }}</button>
              <button type="button" role="tab" [attr.aria-selected]="f.tab === 'advanced'" (click)="show('advanced')">{{ 'pol.tab.advanced' | t }}</button>
            </div>
          }

          @if (f.tab === 'simple' && f.mode !== 'view') {
            <div class="field">
              <span class="label">{{ 'pol.level.title' | t }}</span>
              <div class="levels" role="radiogroup" [attr.aria-label]="'pol.level.title' | t">
                @for (level of levels; track level) {
                  <label class="level">
                    <input type="radio" name="level" [value]="level" [checked]="f.settings.level === level" (change)="setSettings({ level })" />
                    <strong>{{ levelLabel(level) }}</strong>
                    <span class="desc">{{ levelDescription(level) }}</span>
                  </label>
                }
              </div>
            </div>
            <div class="field">
              <span class="label">{{ 'pol.scope.title' | t }}</span>
              <div class="scope" role="radiogroup" [attr.aria-label]="'pol.scope.title' | t">
                <label class="inline"><input type="radio" name="scope" [checked]="f.settings.scope === 'all'" (change)="setSettings({ scope: 'all' })" />{{ 'pol.scope.all' | t }}</label>
                <label class="inline"><input type="radio" name="scope" [checked]="f.settings.scope === 'some'" (change)="setSettings({ scope: 'some' })" />{{ 'pol.scope.some' | t }}</label>
              </div>
              @if (f.settings.scope === 'some') {
                <app-pick-list [choices]="bucketOptions()" [selected]="f.settings.buckets" (selectedChange)="setSettings({ buckets: $event })" [label]="'pol.scope.title' | t" [empty]="'pol.scope.noBuckets' | t" />
                @if (f.settings.buckets.length === 0) {
                  <span class="hint error">{{ 'pol.needBuckets' | t }}</span>
                }
              }
            </div>
            <div class="field">
              <label for="policy-folder">{{ 'pol.folder.label' | t }}</label>
              <input id="policy-folder" name="folder" class="input mono" [ngModel]="f.settings.prefix" (ngModelChange)="setSettings({ prefix: $event })" autocomplete="off" spellcheck="false" placeholder="photos/2024" />
              <span class="hint">{{ 'pol.folder.hint' | t }}</span>
            </div>
          } @else {
            <div class="field">
              <label for="policy-json">{{ 'pol.json.label' | t }}</label>
              @if (f.detailed && f.mode !== 'view') {
                <p class="alert warn"><app-icon name="alert" [size]="18" /><span>{{ 'pol.json.tooDetailed' | t }}</span></p>
              }
              <textarea id="policy-json" name="json" class="textarea code" spellcheck="false" [readOnly]="f.mode === 'view'" [ngModel]="f.text" (ngModelChange)="patch({ text: $event })"></textarea>
              @if (jsonError()) {
                <span class="hint error">{{ 'pol.json.error' | t: { reason: jsonError() } }}</span>
              } @else if (f.mode !== 'view') {
                <span class="hint">{{ 'pol.json.hint' | t }}</span>
              }
            </div>
          }
        </form>
      }
      <ng-container footer>
        <button type="button" class="btn" (click)="form.set(null)">{{ (form()?.mode === 'view' ? 'common.close' : 'common.cancel') | t }}</button>
        @if (form()?.mode !== 'view') {
          <button type="submit" form="policy-form" class="btn primary" [disabled]="busy() || !valid()">
            @if (busy()) {
              <span class="spinner"></span>
            }
            {{ 'common.save' | t }}
          </button>
        }
      </ng-container>
    </app-modal>
  `,
})
export class PoliciesPage implements OnInit {
  private readonly admin = inject(AdminService);
  private readonly s3 = inject(S3Service);
  private readonly toasts = inject(ToastService);
  private readonly dialogs = inject(DialogService);
  protected readonly i18n = inject(I18n);

  protected readonly levels = ACCESS_LEVELS;
  protected readonly rows = signal<PolicyRow[]>([]);
  private readonly buckets = signal<string[]>([]);
  protected readonly loading = signal(true);
  protected readonly query = signal('');
  protected readonly form = signal<Form | null>(null);
  protected readonly busy = signal(false);

  protected readonly shown = computed(() => {
    const query = this.query().trim().toLowerCase();
    return query ? this.rows().filter((row) => `${row.name} ${this.label(row.name)}`.toLowerCase().includes(query)) : this.rows();
  });
  protected readonly bucketOptions = computed(() => this.buckets().map((name) => ({ value: name, label: name })));
  protected readonly title = computed(() => {
    const form = this.form();
    if (!form) {
      return '';
    }
    return form.mode === 'create' ? this.i18n.t('pol.create.title') : this.i18n.t(form.mode === 'view' ? 'pol.view.title' : 'pol.edit.title', { name: this.label(form.name) });
  });

  protected readonly nameError = computed(() => {
    const form = this.form();
    if (!form || form.mode !== 'create' || form.name === '') {
      return '';
    }
    if (policyNameProblem(form.name)) {
      return this.i18n.t('pol.err.name');
    }
    return this.rows().some((row) => row.name === form.name) ? this.i18n.t('pol.err.nameTaken') : '';
  });

  protected readonly jsonError = computed(() => {
    const form = this.form();
    if (!form || form.tab !== 'advanced') {
      return '';
    }
    const result = parsePolicyText(form.text);
    return result.error === 'Statement' ? this.i18n.t('pol.json.noStatement') : (result.error ?? '');
  });

  protected readonly valid = computed(() => {
    const form = this.form();
    if (!form || form.mode === 'view') {
      return false;
    }
    if (form.mode === 'create' && (form.name === '' || this.nameError())) {
      return false;
    }
    return form.tab === 'simple' ? form.settings.scope === 'all' || form.settings.buckets.length > 0 : parsePolicyText(form.text).document !== undefined;
  });

  ngOnInit(): void {
    void this.load();
  }

  protected label(name: string): string {
    return policyLabel(this.i18n, name);
  }

  protected levelLabel(level: AccessLevel): string {
    return this.i18n.t(`pol.level.${level}` as MessageKey);
  }

  protected levelDescription(level: AccessLevel): string {
    return this.i18n.t(`pol.level.${level}.desc` as MessageKey);
  }

  /** What a permission set allows, in a few words. */
  protected summary(row: PolicyRow): string {
    const settings = row.settings;
    if (!settings) {
      return row.builtin ? policyDescription(this.i18n, row.name) : this.i18n.t('pol.summary.custom');
    }
    const level = this.levelLabel(settings.level);
    const where = settings.scope === 'all' ? this.i18n.t('pol.summary.all', { level }) : this.i18n.t('pol.summary.some', { level, count: settings.buckets.length });
    const folder = cleanPrefix(settings.prefix);
    return folder ? this.i18n.t('pol.summary.folder', { summary: where, folder }) : where;
  }

  protected async load(): Promise<void> {
    this.loading.set(true);
    try {
      const [policies, buckets] = await Promise.all([this.admin.policies(), this.s3.listBuckets()]);
      const rank = (name: string) => (BUILTIN_POLICIES.includes(name) ? BUILTIN_POLICIES.indexOf(name) : BUILTIN_POLICIES.length);
      this.rows.set(
        Object.entries(policies ?? {})
          .map(([name, document]) => ({ name, builtin: BUILTIN_POLICIES.includes(name), document, settings: readPolicy(document) }))
          .sort((a, b) => rank(a.name) - rank(b.name) || a.name.localeCompare(b.name)),
      );
      this.buckets.set(buckets.map((bucket) => bucket.name).sort());
    } catch (error) {
      this.toasts.error(error);
    } finally {
      this.loading.set(false);
    }
  }

  protected patch(change: Partial<Form>): void {
    this.form.update((form) => (form ? { ...form, ...change } : form));
  }

  protected setSettings(change: Partial<PolicySettings>): void {
    this.form.update((form) => (form ? { ...form, settings: { ...form.settings, ...change } } : form));
  }

  /** Switching to the advanced tab writes the simple settings out as text; going back reads the text when it can. */
  protected show(tab: 'simple' | 'advanced'): void {
    const form = this.form();
    if (!form || form.tab === tab) {
      return;
    }
    if (tab === 'advanced') {
      this.patch({ tab, text: JSON.stringify(buildPolicy(form.settings), null, 2) });
      return;
    }
    const parsed = parsePolicyText(form.text).document;
    const settings = parsed ? readPolicy(parsed) : null;
    if (settings) {
      this.patch({ tab, settings });
    } else {
      this.patch({ detailed: true });
    }
  }

  protected openCreate(): void {
    this.form.set({ mode: 'create', name: '', tab: 'simple', settings: START, text: '', detailed: false });
  }

  protected open(row: PolicyRow): void {
    const text = JSON.stringify(row.document, null, 2);
    if (row.builtin) {
      this.form.set({ mode: 'view', name: row.name, tab: 'advanced', settings: row.settings ?? START, text, detailed: row.settings === null });
    } else if (row.settings) {
      this.form.set({ mode: 'edit', name: row.name, tab: 'simple', settings: row.settings, text, detailed: false });
    } else {
      this.form.set({ mode: 'edit', name: row.name, tab: 'advanced', settings: START, text, detailed: true });
    }
  }

  protected async save(): Promise<void> {
    const form = this.form();
    if (!form || !this.valid()) {
      return;
    }
    const document = form.tab === 'simple' ? buildPolicy(form.settings) : parsePolicyText(form.text).document;
    this.busy.set(true);
    try {
      await this.admin.putPolicy(form.name, document);
      this.toasts.success(this.i18n.t('pol.saved', { name: form.name }));
      this.form.set(null);
    } catch (error) {
      this.toasts.error(error);
    } finally {
      this.busy.set(false);
      await this.load();
    }
  }

  protected async remove(row: PolicyRow): Promise<void> {
    const confirmed = await this.dialogs.confirm({
      title: this.i18n.t('pol.delete.title', { name: row.name }),
      message: this.i18n.t('pol.delete.body'),
      confirm: this.i18n.t('common.delete'),
      cancel: this.i18n.t('common.cancel'),
      danger: true,
    });
    if (!confirmed) {
      return;
    }
    try {
      await this.admin.removePolicy(row.name);
      this.toasts.success(this.i18n.t('pol.deleted', { name: row.name }));
    } catch (error) {
      this.toasts.error(error);
    }
    await this.load();
  }
}
