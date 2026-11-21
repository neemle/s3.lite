import { ChangeDetectionStrategy, Component, effect, inject, input, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { AccessService } from '../core/access.service';
import { AdminService } from '../core/admin.service';
import { DialogService } from '../core/dialog.service';
import { I18n, MessageKey, TranslatePipe } from '../core/i18n';
import { S3Service } from '../core/s3.service';
import { ToastService } from '../core/toast.service';
import { Icon } from '../shared/icon';
import { LIFECYCLE_ACTIONS, LifecycleAction, LifecycleRule, SimpleRule, buildLifecycle, folderPrefix, freshRuleId, parseLifecycle, ruleProblem } from './lifecycle';

interface Form {
  /** The id of the rule being changed; empty for a new one. */
  editing: string;
  action: LifecycleAction;
  days: number;
  tier: string;
  whole: boolean;
  folder: string;
}

/** The automatic rules of a bucket, in words: delete after some days, move to a tier, clean up what was left behind. */
@Component({
  selector: 'app-rules-panel',
  imports: [FormsModule, Icon, TranslatePipe],
  changeDetection: ChangeDetectionStrategy.OnPush,
  styles: `
    :host { display: grid; gap: var(--s4); }
    .rules { display: grid; gap: var(--s2); }
    .rule { display: flex; align-items: center; gap: var(--s3); padding: var(--s3); border: 1px solid var(--line); border-radius: var(--r-sm); }
    .rule.off { opacity: 0.65; }
    .rule .text { flex: 1; min-width: 0; overflow-wrap: anywhere; }
    .rule .note { display: block; color: var(--text-2); font-size: var(--fs-sm); }
    .actions { display: flex; gap: var(--s1); flex: none; }
    .choices { display: grid; gap: var(--s2); }
    label.choice { display: grid; grid-template-columns: auto 1fr; gap: 0 var(--s3); padding: var(--s3); border: 1px solid var(--line); border-radius: var(--r-sm); cursor: pointer; }
    label.choice:has(input:checked) { border-color: var(--accent); background: var(--accent-soft); }
    label.choice .desc { grid-column: 2; color: var(--text-2); font-size: var(--fs-sm); }
    label.inline { display: flex; align-items: center; gap: var(--s2); cursor: pointer; }
    .form { display: grid; gap: var(--s4); padding: var(--s4); border: 1px solid var(--line-strong); border-radius: var(--r-md); background: var(--surface-2); }
    .form .foot { display: flex; gap: var(--s2); justify-content: flex-end; }
    .days { max-width: 10rem; }
  `,
  template: `
    <p class="muted">{{ 'lc.hint' | t }}</p>
    @if (loading()) {
      <p class="muted"><span class="spinner"></span> {{ 'common.loading' | t }}</p>
    } @else {
      @if (rules().length === 0 && !form()) {
        <p class="muted">{{ 'lc.empty' | t }}</p>
      }
      <div class="rules">
        @for (rule of rules(); track rule.id) {
          <div class="rule" [class.off]="!rule.enabled">
            <div class="text">
              @if (rule.kind === 'simple') {
                {{ summary(rule) }}
              } @else {
                <strong>{{ 'lc.custom' | t }}</strong> <span class="mono">{{ rule.id }}</span>
                <span class="note">{{ 'lc.custom.note' | t }}</span>
              }
              @if (!rule.enabled) {
                <span class="badge">{{ 'lc.off' | t }}</span>
              }
            </div>
            <div class="actions">
              @if (rule.kind === 'simple') {
                <button type="button" class="btn sm" (click)="edit(rule)" [disabled]="busy()">{{ 'common.edit' | t }}</button>
              }
              <button type="button" class="btn sm" (click)="toggle(rule)" [disabled]="busy()">{{ (rule.enabled ? 'lc.switchOff' : 'lc.switchOn') | t }}</button>
              <button type="button" class="btn sm danger" (click)="remove(rule)" [disabled]="busy()" [attr.aria-label]="'common.delete' | t"><app-icon name="trash" [size]="14" /></button>
            </div>
          </div>
        }
      </div>

      @if (form(); as f) {
        <form class="form" (ngSubmit)="save()">
          <h3>{{ (f.editing ? 'lc.form.title.edit' : 'lc.form.title.add') | t }}</h3>
          <div class="field">
            <span class="label">{{ 'lc.form.what' | t }}</span>
            <div class="choices" role="radiogroup" [attr.aria-label]="'lc.form.what' | t">
              @for (action of availableActions(); track action) {
                <label class="choice">
                  <input type="radio" name="action" [checked]="f.action === action" (change)="patch({ action })" />
                  <strong>{{ actionLabel(action) }}</strong>
                  <span class="desc">{{ actionDescription(action) }}</span>
                </label>
              }
            </div>
          </div>
          <div class="field days">
            <label for="rule-days">{{ 'lc.form.days' | t }}</label>
            <input id="rule-days" name="days" type="number" min="1" class="input" [ngModel]="f.days" (ngModelChange)="patch({ days: +$event })" />
            @if (problem() === 'days') {
              <span class="hint error">{{ 'lc.form.err.days' | t }}</span>
            }
          </div>
          @if (f.action === 'transition') {
            <div class="field">
              <label for="rule-tier">{{ 'lc.form.tier' | t }}</label>
              @if (tiers().length > 0) {
                <select id="rule-tier" name="tier" class="select" [ngModel]="f.tier" (ngModelChange)="patch({ tier: $event })">
                  <option value="">{{ 'lc.form.tierPick' | t }}</option>
                  @for (tier of tiers(); track tier) {
                    <option [value]="tier">{{ tier }}</option>
                  }
                </select>
              } @else {
                <p class="muted">{{ 'lc.form.noTiers' | t }}</p>
              }
              @if (problem() === 'tier' && tiers().length > 0) {
                <span class="hint error">{{ 'lc.form.err.tier' | t }}</span>
              }
            </div>
          }
          <div class="field">
            <span class="label">{{ 'lc.form.where' | t }}</span>
            <label class="inline"><input type="radio" name="where" [checked]="f.whole" (change)="patch({ whole: true })" />{{ 'lc.form.whereAll' | t }}</label>
            <label class="inline"><input type="radio" name="where" [checked]="!f.whole" (change)="patch({ whole: false })" />{{ 'lc.form.whereFolder' | t }}</label>
            @if (!f.whole) {
              <input name="folder" class="input mono" [attr.aria-label]="'lc.form.folder' | t" [placeholder]="'lc.form.folderHint' | t" [ngModel]="f.folder" (ngModelChange)="patch({ folder: $event })" autocomplete="off" spellcheck="false" />
            }
          </div>
          <div class="foot">
            <button type="button" class="btn" (click)="form.set(null)">{{ 'common.cancel' | t }}</button>
            <button type="submit" class="btn primary" [disabled]="busy() || problem() !== null || (f.action === 'transition' && tiers().length === 0)">{{ 'common.save' | t }}</button>
          </div>
        </form>
      } @else {
        <div><button type="button" class="btn" (click)="openAdd()" [disabled]="busy()"><app-icon name="plus" [size]="16" />{{ 'lc.add' | t }}</button></div>
      }
    }
  `,
})
export class RulesPanel {
  readonly bucket = input.required<string>();
  /** The panel is the one on show: it loads when it first is. */
  readonly active = input(true);

  private readonly s3 = inject(S3Service);
  private readonly admin = inject(AdminService);
  private readonly access = inject(AccessService);
  private readonly toasts = inject(ToastService);
  private readonly dialogs = inject(DialogService);
  protected readonly i18n = inject(I18n);

  protected readonly rules = signal<LifecycleRule[]>([]);
  protected readonly tiers = signal<string[]>([]);
  protected readonly loading = signal(true);
  protected readonly busy = signal(false);
  protected readonly form = signal<Form | null>(null);
  private loaded = '';

  constructor() {
    effect(() => {
      const bucket = this.bucket();
      if (this.active() && this.loaded !== bucket) {
        this.loaded = bucket;
        void this.load(bucket);
      }
    });
  }

  private async load(bucket: string): Promise<void> {
    this.loading.set(true);
    this.form.set(null);
    try {
      const [xml, tiers] = await Promise.all([this.s3.lifecycle(bucket), this.access.isAdmin() ? this.admin.tiers().catch(() => []) : Promise.resolve([])]);
      this.rules.set(parseLifecycle(xml));
      this.tiers.set((tiers ?? []).map((tier) => tier.Name).sort());
    } catch (error) {
      this.toasts.error(error);
    } finally {
      this.loading.set(false);
    }
  }

  protected availableActions(): LifecycleAction[] {
    // Moving files needs the tiers an administrator set up; a person who cannot see them cannot choose one.
    return LIFECYCLE_ACTIONS.filter((action) => action !== 'transition' || this.access.isAdmin() === true || this.form()?.action === 'transition');
  }

  protected actionLabel(action: LifecycleAction): string {
    return this.i18n.t(`lc.action.${action}` as MessageKey);
  }

  protected actionDescription(action: LifecycleAction): string {
    return this.i18n.t(`lc.action.${action}.desc` as MessageKey);
  }

  protected summary(rule: SimpleRule): string {
    const scope = rule.prefix ? this.i18n.t('lc.scope.prefix', { prefix: rule.prefix }) : this.i18n.t('lc.scope.all');
    return this.i18n.t(`lc.sum.${rule.action}` as MessageKey, { scope, count: rule.days, tier: rule.tier });
  }

  protected problem(): 'days' | 'tier' | null {
    const form = this.form();
    return form ? ruleProblem({ kind: 'simple', id: '', enabled: true, prefix: '', action: form.action, days: form.days, tier: form.tier }) : null;
  }

  protected patch(change: Partial<Form>): void {
    this.form.update((form) => (form ? { ...form, ...change } : form));
  }

  protected openAdd(): void {
    this.form.set({ editing: '', action: 'expire', days: 30, tier: '', whole: true, folder: '' });
  }

  protected edit(rule: SimpleRule): void {
    this.form.set({ editing: rule.id, action: rule.action, days: rule.days, tier: rule.tier, whole: rule.prefix === '', folder: rule.prefix.replace(/\/$/, '') });
  }

  protected async save(): Promise<void> {
    const form = this.form();
    if (!form || this.problem() !== null) {
      return;
    }
    const rule: SimpleRule = {
      kind: 'simple',
      id: form.editing || freshRuleId(this.rules()),
      enabled: this.rules().find((existing) => existing.id === form.editing)?.enabled ?? true,
      prefix: form.whole ? '' : folderPrefix(form.folder),
      action: form.action,
      days: form.days,
      tier: form.action === 'transition' ? form.tier : '',
    };
    const next = form.editing ? this.rules().map((existing) => (existing.id === form.editing ? rule : existing)) : [...this.rules(), rule];
    if (await this.write(next)) {
      this.toasts.success(this.i18n.t('lc.saved'));
      this.form.set(null);
    }
  }

  protected async toggle(rule: LifecycleRule): Promise<void> {
    if (await this.write(this.rules().map((existing) => (existing.id === rule.id ? { ...existing, enabled: !existing.enabled } : existing)))) {
      this.toasts.success(this.i18n.t('lc.saved'));
    }
  }

  protected async remove(rule: LifecycleRule): Promise<void> {
    const confirmed = await this.dialogs.confirm({ title: this.i18n.t('lc.delete.title'), message: this.i18n.t('lc.delete.body'), confirm: this.i18n.t('common.delete'), cancel: this.i18n.t('common.cancel'), danger: true });
    if (confirmed && (await this.write(this.rules().filter((existing) => existing.id !== rule.id)))) {
      this.toasts.success(this.i18n.t('lc.removed'));
    }
  }

  /** Saves the rules; true when the server took them. */
  private async write(rules: LifecycleRule[]): Promise<boolean> {
    this.busy.set(true);
    try {
      if (rules.length === 0) {
        await this.s3.deleteLifecycle(this.bucket());
      } else {
        await this.s3.setLifecycle(this.bucket(), buildLifecycle(rules));
      }
      this.rules.set(rules);
      return true;
    } catch (error) {
      this.toasts.error(error);
      return false;
    } finally {
      this.busy.set(false);
    }
  }
}
