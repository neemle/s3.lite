import { NgTemplateOutlet } from '@angular/common';
import { ChangeDetectionStrategy, Component, OnInit, computed, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { AdminService, ConfigHistoryEntry, ConfigLine } from '../core/admin.service';
import { DialogService } from '../core/dialog.service';
import { I18n, MessageKey, TranslatePipe } from '../core/i18n';
import { ToastService } from '../core/toast.service';
import { Icon } from '../shared/icon';
import { Modal } from '../shared/modal';
import {
  Control,
  KeyHelp,
  SETTING_GROUPS,
  SubsystemHelp,
  buildLine,
  controlFor,
  defaultOf,
  groupOf,
  isOn,
  plainDescription,
  prettyKey,
  targetNameProblem,
  targetsOf,
  valuesOf,
} from './config-model';

type GroupId = (typeof SETTING_GROUPS)[number]['id'];

/** A subsystem that can have several named connections. */
export function isMultiTarget(subsystem: string): boolean {
  return subsystem.startsWith('notify_') || ['logger_webhook', 'audit_webhook', 'audit_kafka', 'identity_openid'].includes(subsystem);
}

interface Field {
  key: string;
  label: string;
  hint: string;
  placeholder: string;
  control: Control;
  required: boolean;
  type: string;
}

interface Dialog {
  subsystem: string;
  /** The connection being edited; empty for a subsystem without connections. */
  target: string;
  adding: boolean;
  /** The name typed for a new connection. */
  name: string;
  help: SubsystemHelp | null;
  initial: Record<string, string>;
  values: Record<string, string>;
  error: string;
}

interface Card {
  subsystem: string;
  title: string;
  description: string;
  multi: boolean;
  /** `on`, `off` or `''` when the subsystem has no switch of its own. */
  state: '' | 'on' | 'off' | 'notSet';
  targets: { target: string; on: boolean }[];
}

/** The settings of the storage, in groups, with a form for each subsystem made from what the server says about its keys. */
@Component({
  selector: 'app-settings-page',
  imports: [FormsModule, Icon, Modal, NgTemplateOutlet, TranslatePipe],
  changeDetection: ChangeDetectionStrategy.OnPush,
  styles: `
    .cards { display: grid; gap: var(--s4); }
    .card.sub { display: grid; gap: var(--s3); }
    .sub .top { display: flex; align-items: flex-start; gap: var(--s3); flex-wrap: wrap; }
    .sub .top .grow { flex: 1; min-width: 12rem; }
    .sub h3 { font-size: var(--fs-lg); }
    .sub p.desc { color: var(--text-2); margin-top: 2px; }
    .targets { display: grid; gap: var(--s2); }
    .target { display: flex; align-items: center; gap: var(--s3); padding: var(--s2) var(--s3); border: 1px solid var(--line); border-radius: var(--r-sm); }
    .target .name { flex: 1; font-weight: 500; overflow-wrap: anywhere; }
    .group-note { color: var(--text-2); margin: 0 0 var(--s3); }
    .switchline { display: flex; align-items: center; justify-content: space-between; gap: var(--s4); }
    .fields { display: grid; gap: var(--s4); }
    details summary { cursor: pointer; color: var(--text-2); font-weight: 500; }
    details[open] summary { margin-bottom: var(--s3); }
    .history { display: grid; gap: var(--s2); }
    .entry { display: flex; align-items: center; gap: var(--s3); padding: var(--s2) var(--s3); border: 1px solid var(--line); border-radius: var(--r-sm); }
    .entry .when { flex: 1; }
    .entry .when small { display: block; color: var(--text-2); }
    .restart { display: flex; gap: var(--s3); align-items: flex-start; }
  `,
  template: `
    <div class="page">
      <div class="page-head">
        <div>
          <h1>{{ 'cfg.title' | t }}</h1>
          <p>{{ 'cfg.subtitle' | t }}</p>
        </div>
        <div class="row">
          <div class="search">
            <app-icon class="ico" name="search" [size]="16" />
            <input class="input" type="search" [placeholder]="'cfg.search' | t" [attr.aria-label]="'cfg.search' | t" [ngModel]="query()" (ngModelChange)="query.set($event)" />
          </div>
          <button type="button" class="btn" (click)="openHistory()"><app-icon name="clock" [size]="16" />{{ 'cfg.history' | t }}</button>
        </div>
      </div>

      @if (restart()) {
        <div class="alert warn restart" role="status">
          <app-icon name="refresh" [size]="20" />
          <div><strong>{{ 'cfg.restart.title' | t }}</strong><br />{{ 'cfg.restart.body' | t }}</div>
        </div>
      }

      @if (!query().trim()) {
        <div class="tabs" role="tablist">
          @for (group of groups; track group) {
            <button type="button" role="tab" [attr.aria-selected]="group === selected()" (click)="selected.set(group)">{{ groupLabel(group) }}</button>
          }
        </div>
      }

      @if (loading() && lines().length === 0) {
        <span class="skeleton" style="height: 12rem"></span>
      } @else {
        @if (!query().trim() && groupNote(selected())) {
          <p class="group-note">{{ groupNote(selected()) }}</p>
        }
        <div class="cards">
          @for (card of shown(); track card.subsystem) {
            <section class="card sub">
              <div class="top">
                <div class="grow">
                  <h3>{{ card.title }}</h3>
                  @if (card.description) {
                    <p class="desc">{{ card.description }}</p>
                  }
                </div>
                @if (!card.multi) {
                  @if (card.state === 'on' || card.state === 'off' || card.state === 'notSet') {
                    <span class="badge" [class.ok]="card.state === 'on'">{{ stateLabel(card.state) }}</span>
                  }
                  <button type="button" class="btn" (click)="edit(card.subsystem, '')">{{ (card.state === 'notSet' || card.state === 'off' ? 'cfg.setUp' : 'cfg.change') | t }}</button>
                } @else {
                  <button type="button" class="btn" (click)="add(card.subsystem)"><app-icon name="plus" [size]="16" />{{ 'cfg.addTarget' | t }}</button>
                }
              </div>
              @if (card.multi) {
                @if (card.targets.length === 0) {
                  <p class="muted">{{ 'cfg.noTargets' | t }}</p>
                } @else {
                  <div class="targets">
                    @for (target of card.targets; track target.target) {
                      <div class="target">
                        <span class="name mono">{{ target.target }}</span>
                        <span class="badge" [class.ok]="target.on">{{ (target.on ? 'cfg.state.on' : 'cfg.state.off') | t }}</span>
                        <button type="button" class="btn sm" (click)="edit(card.subsystem, target.target)">{{ 'cfg.change' | t }}</button>
                        <button type="button" class="btn sm danger" (click)="remove(card.subsystem, target.target)">{{ 'cfg.remove' | t }}</button>
                      </div>
                    }
                  </div>
                }
              }
            </section>
          } @empty {
            <div class="card empty"><p>{{ 'cfg.noMatch' | t: { query: query() } }}</p></div>
          }
        </div>
      }
    </div>

    <app-modal [wide]="true" [open]="dialog() !== null" [title]="dialogTitle()" [description]="dialogDescription()" (closed)="dialog.set(null)">
      @if (dialog(); as d) {
        @if (!d.help) {
          <p class="muted"><span class="spinner"></span> {{ 'common.loading' | t }}</p>
        } @else {
          <form class="stack" id="config-form" (ngSubmit)="save()">
            @if (d.adding) {
              <div class="field">
                <label for="cfg-target">{{ 'cfg.targetName' | t }}</label>
                <input id="cfg-target" name="targetName" class="input mono" [ngModel]="d.name" (ngModelChange)="patchName($event)" autocomplete="off" spellcheck="false" required />
                <span class="hint" [class.error]="nameError()">{{ nameError() || ('cfg.targetNameHint' | t) }}</span>
              </div>
            }
            <div class="fields">
              @for (field of primary(); track field.key) {
                <ng-container *ngTemplateOutlet="fieldTpl; context: { $implicit: field }" />
              }
            </div>
            @if (more().length > 0) {
              <details>
                <summary>{{ 'common.advanced' | t }}</summary>
                <div class="fields">
                  @for (field of more(); track field.key) {
                    <ng-container *ngTemplateOutlet="fieldTpl; context: { $implicit: field }" />
                  }
                </div>
              </details>
            }
            @if (d.error) {
              <p class="alert bad" role="alert"><app-icon name="alert" [size]="18" /><span>{{ d.error }}</span></p>
            }
          </form>
        }
      }
      <ng-container footer>
        @if (dialog() && !dialog()!.adding && !isMulti(dialog()!.subsystem)) {
          <button type="button" class="btn ghost" (click)="reset()" style="margin-right: auto">{{ 'cfg.reset' | t }}</button>
        }
        <button type="button" class="btn" (click)="dialog.set(null)">{{ 'common.cancel' | t }}</button>
        <button type="submit" form="config-form" class="btn primary" [disabled]="busy() || !canSave()">
          @if (busy()) {
            <span class="spinner"></span>
          }
          {{ 'common.save' | t }}
        </button>
      </ng-container>
    </app-modal>

    <ng-template #fieldTpl let-field>
      <div class="field">
        @if (field.control.kind === 'switch') {
          <div class="switchline">
            <label [for]="'cfg-' + field.key">{{ field.label }}</label>
            <label class="switch">
              <input type="checkbox" [id]="'cfg-' + field.key" [name]="field.key" [checked]="on(field)" (change)="setSwitch(field, $any($event.target).checked)" />
              <span class="track" aria-hidden="true"></span>
            </label>
          </div>
        } @else {
          <label [for]="'cfg-' + field.key">{{ field.label }}@if (field.required) { <span class="muted"> ({{ 'cfg.required' | t }})</span> }</label>
          @switch (field.control.kind) {
            @case ('choice') {
              <select [id]="'cfg-' + field.key" [name]="field.key" class="select" [ngModel]="value(field.key)" (ngModelChange)="setValue(field.key, $event)">
                <option value="">{{ field.placeholder }}</option>
                @for (option of field.control.options; track option) {
                  <option [value]="option">{{ option }}</option>
                }
              </select>
            }
            @case ('number') {
              <input [id]="'cfg-' + field.key" [name]="field.key" type="number" class="input" [ngModel]="value(field.key)" (ngModelChange)="setValue(field.key, '' + ($event ?? ''))" [placeholder]="field.placeholder" autocomplete="off" />
            }
            @default {
              <input [id]="'cfg-' + field.key" [name]="field.key" [type]="field.control.secret ? 'password' : 'text'" class="input" [class.mono]="field.type === 'url' || field.type === 'path' || field.type === 'address'" [ngModel]="value(field.key)" (ngModelChange)="setValue(field.key, $event)" [placeholder]="field.control.secret ? ('cfg.secretKept' | t) : field.placeholder" [attr.autocomplete]="field.control.secret ? 'new-password' : 'off'" spellcheck="false" />
            }
          }
        }
        @if (field.hint) {
          <span class="hint">{{ field.hint }}</span>
        }
      </div>
    </ng-template>

    <app-modal [open]="historyOpen()" [title]="'cfg.history.title' | t" [description]="'cfg.history.desc' | t" (closed)="historyOpen.set(false)">
      <div class="history">
        @for (entry of history(); track entry.restoreId) {
          <div class="entry">
            <div class="when">{{ i18n.date(entry.createTime) }}<small>{{ i18n.ago(entry.createTime) }}</small></div>
            <button type="button" class="btn sm" (click)="restore(entry)">{{ 'cfg.history.restore' | t }}</button>
          </div>
        } @empty {
          <p class="muted">{{ 'cfg.history.empty' | t }}</p>
        }
      </div>
      <ng-container footer>
        <button type="button" class="btn" (click)="historyOpen.set(false)">{{ 'common.close' | t }}</button>
      </ng-container>
    </app-modal>
  `,
})
export class SettingsPage implements OnInit {
  private readonly admin = inject(AdminService);
  private readonly toasts = inject(ToastService);
  private readonly dialogs = inject(DialogService);
  protected readonly i18n = inject(I18n);

  protected readonly groups: GroupId[] = SETTING_GROUPS.map((group) => group.id);
  protected readonly lines = signal<ConfigLine[]>([]);
  protected readonly history = signal<ConfigHistoryEntry[]>([]);
  protected readonly loading = signal(true);
  protected readonly restart = signal(false);
  protected readonly query = signal('');
  protected readonly selected = signal<GroupId>('general');
  protected readonly dialog = signal<Dialog | null>(null);
  protected readonly busy = signal(false);
  protected readonly historyOpen = signal(false);

  /** Every subsystem the server has, in the order of the groups. */
  private readonly cards = computed<Card[]>(() => {
    const lines = this.lines();
    const known = SETTING_GROUPS.flatMap((group) => group.subsystems);
    const present = new Set(lines.map((line) => line.subsystem));
    const order = [...known.filter((name) => present.has(name)), ...[...present].filter((name) => !known.includes(name))];
    return order.map((subsystem) => this.cardOf(subsystem, lines));
  });

  protected readonly shown = computed(() => {
    const query = this.query().trim().toLowerCase();
    if (query) {
      return this.cards().filter((card) => `${card.title} ${card.description} ${card.subsystem}`.toLowerCase().includes(query));
    }
    return this.cards().filter((card) => groupOf(card.subsystem) === this.selected());
  });

  protected readonly fields = computed<Field[]>(() => {
    const help = this.dialog()?.help;
    return help ? help.keysHelp.map((key) => this.fieldOf(help.subSys, key)) : [];
  });
  protected readonly primary = computed(() => {
    const fields = this.fields();
    const required = fields.filter((field) => field.required && field.key !== 'enable');
    return required.length > 0 ? fields.filter((field) => field.required || field.key === 'enable') : fields;
  });
  protected readonly more = computed(() => {
    const primary = new Set(this.primary().map((field) => field.key));
    return this.fields().filter((field) => !primary.has(field.key));
  });

  protected readonly nameError = computed(() => {
    const dialog = this.dialog();
    if (!dialog?.adding || dialog.name === '') {
      return '';
    }
    if (targetNameProblem(dialog.name)) {
      return this.i18n.t('cfg.err.targetName');
    }
    return targetsOf(this.lines(), dialog.subsystem).some((line) => line.target === dialog.name) ? this.i18n.t('cfg.err.targetTaken') : '';
  });

  protected readonly dialogTitle = computed(() => {
    const dialog = this.dialog();
    if (!dialog) {
      return '';
    }
    const title = this.subsystemTitle(dialog.subsystem);
    if (dialog.adding) {
      return this.i18n.t('cfg.add.title', { name: title });
    }
    return dialog.target ? `${title}: ${dialog.target}` : title;
  });
  protected readonly dialogDescription = computed(() => {
    const dialog = this.dialog();
    return dialog ? this.subsystemDescription(dialog.subsystem, dialog.help) : '';
  });

  protected readonly canSave = computed(() => {
    const dialog = this.dialog();
    if (!dialog?.help) {
      return false;
    }
    if (dialog.adding) {
      if (dialog.name === '' || this.nameError()) {
        return false;
      }
      return this.fields().every((field) => !field.required || field.key === 'enable' || (dialog.values[field.key] ?? '').trim() !== '');
    }
    return true;
  });

  ngOnInit(): void {
    void this.load();
  }

  protected isMulti(subsystem: string): boolean {
    return isMultiTarget(subsystem);
  }

  protected groupLabel(group: GroupId): string {
    return this.i18n.t(`cfg.group.${group}` as MessageKey);
  }

  protected groupNote(group: GroupId): string {
    return this.i18n.maybe(`cfg.group.${group}.desc`) ?? '';
  }

  protected stateLabel(state: 'on' | 'off' | 'notSet'): string {
    return this.i18n.t(`cfg.state.${state}` as MessageKey);
  }

  private subsystemTitle(subsystem: string): string {
    return this.i18n.maybe(`cfg.sub.${subsystem}`) ?? prettyKey(subsystem);
  }

  private subsystemDescription(subsystem: string, help?: SubsystemHelp | null): string {
    const own = this.i18n.maybe(`cfg.subdesc.${subsystem}`);
    if (own) {
      return own;
    }
    if (subsystem.startsWith('notify_')) {
      return this.i18n.t('cfg.subdesc.notify', { name: this.subsystemTitle(subsystem) });
    }
    return help?.description ?? '';
  }

  private cardOf(subsystem: string, lines: ConfigLine[]): Card {
    const multi = isMultiTarget(subsystem);
    const own = lines.find((line) => line.subsystem === subsystem && line.target === '');
    const values = valuesOf(lines, subsystem, '');
    let state: Card['state'] = '';
    if (!multi) {
      if ('enable' in values) {
        state = isOn(values['enable'], { on: 'on' }) ? 'on' : values['enable'] === '' && own?.commented ? 'notSet' : 'off';
      } else if (own?.commented) {
        state = 'notSet';
      }
    }
    return {
      subsystem,
      title: this.subsystemTitle(subsystem),
      description: this.subsystemDescription(subsystem),
      multi,
      state,
      targets: targetsOf(lines, subsystem).filter((line) => !line.commented).map((line) => ({ target: line.target, on: isOn(valuesOf(lines, subsystem, line.target)['enable'], { on: 'on' }) })),
    };
  }

  private fieldOf(subsystem: string, help: KeyHelp): Field {
    const control = controlFor(help);
    const fallback = defaultOf(help);
    const hint = this.i18n.maybe(`cfg.help.${subsystem}.${help.key}`) ?? (help.type === 'duration' ? this.i18n.t('cfg.hint.duration') : help.type === 'csv' ? this.i18n.t('cfg.hint.csv') : plainDescription(help));
    return {
      key: help.key,
      label: this.i18n.maybe(`cfg.key.${subsystem}.${help.key}`) ?? this.i18n.maybe(`cfg.key.${help.key}`) ?? prettyKey(help.key),
      hint,
      placeholder: fallback === undefined || fallback === '' ? '' : this.i18n.t('cfg.default', { value: fallback }),
      control,
      required: !help.optional,
      type: help.type,
    };
  }

  protected on(field: Field): boolean {
    return control(field).kind === 'switch' && isOn(this.dialog()?.values[field.key], control(field) as { on: string });
  }

  protected value(key: string): string {
    return this.dialog()?.values[key] ?? '';
  }

  protected setValue(key: string, value: string): void {
    this.dialog.update((dialog) => (dialog ? { ...dialog, values: { ...dialog.values, [key]: value } } : dialog));
  }

  protected setSwitch(field: Field, on: boolean): void {
    const current = control(field);
    if (current.kind === 'switch') {
      this.setValue(field.key, on ? current.on : current.off);
    }
  }

  protected patchName(name: string): void {
    this.dialog.update((dialog) => (dialog ? { ...dialog, name } : dialog));
  }

  protected async load(): Promise<void> {
    this.loading.set(true);
    try {
      const [lines, history] = await Promise.all([this.admin.config(), this.admin.configHistory()]);
      this.lines.set(lines);
      this.history.set((history ?? []).slice().reverse());
    } catch (error) {
      this.toasts.error(error);
    } finally {
      this.loading.set(false);
    }
  }

  protected edit(subsystem: string, target: string): void {
    void this.openDialog({ subsystem, target, adding: false, name: target });
  }

  protected add(subsystem: string): void {
    void this.openDialog({ subsystem, target: '', adding: true, name: '' });
  }

  private async openDialog(start: Pick<Dialog, 'subsystem' | 'target' | 'adding' | 'name'>): Promise<void> {
    const initial = start.adding ? {} : valuesOf(this.lines(), start.subsystem, start.target);
    this.dialog.set({ ...start, help: null, initial, values: { ...initial }, error: '' });
    try {
      const help = await this.admin.configHelp(start.subsystem);
      this.dialog.update((dialog) => {
        if (!dialog || dialog.subsystem !== start.subsystem) {
          return dialog;
        }
        const values = { ...dialog.values };
        // A new connection starts switched on; a secret is never shown, so its field starts empty.
        if (start.adding && help.keysHelp.some((key) => key.key === 'enable')) {
          values['enable'] = 'on';
        }
        for (const key of help.keysHelp) {
          if (controlFor(key).kind === 'text' && (controlFor(key) as { secret: boolean }).secret) {
            values[key.key] = '';
          }
        }
        return { ...dialog, help, values };
      });
    } catch (error) {
      this.dialog.set(null);
      this.toasts.error(error);
    }
  }

  protected async save(): Promise<void> {
    const dialog = this.dialog();
    if (!dialog?.help || !this.canSave()) {
      return;
    }
    const changes = dialog.help.keysHelp
      .map((key) => ({ key: key.key, value: (dialog.values[key.key] ?? '').trim(), before: dialog.initial[key.key] ?? '', secret: this.isSecret(key) }))
      .filter((change) => (dialog.adding ? change.value !== '' : change.secret ? change.value !== '' : change.value !== change.before))
      .map(({ key, value }) => ({ key, value }));
    if (changes.length === 0) {
      this.toasts.info(this.i18n.t('cfg.nothingChanged'));
      this.dialog.set(null);
      return;
    }
    this.busy.set(true);
    try {
      const target = dialog.adding ? dialog.name : dialog.target;
      const needsRestart = await this.admin.setConfig(buildLine(dialog.subsystem, target, changes));
      this.restart.update((value) => value || needsRestart);
      this.toasts.success(this.i18n.t('cfg.saved', { name: this.subsystemTitle(dialog.subsystem) }));
      this.dialog.set(null);
      await this.load();
    } catch (error) {
      this.dialog.update((current) => (current ? { ...current, error: error instanceof Error ? error.message : String(error) } : current));
    } finally {
      this.busy.set(false);
    }
  }

  private isSecret(key: KeyHelp): boolean {
    const kind = controlFor(key);
    return kind.kind === 'text' && kind.secret;
  }

  protected async reset(): Promise<void> {
    const dialog = this.dialog();
    if (!dialog) {
      return;
    }
    const title = this.subsystemTitle(dialog.subsystem);
    const confirmed = await this.dialogs.confirm({ title: this.i18n.t('cfg.reset.title', { name: title }), message: this.i18n.t('cfg.reset.body'), confirm: this.i18n.t('cfg.reset'), cancel: this.i18n.t('common.cancel'), danger: true });
    if (confirmed) {
      await this.forget(dialog.subsystem, dialog.target, this.i18n.t('cfg.reset.done', { name: title }));
      this.dialog.set(null);
    }
  }

  protected async remove(subsystem: string, target: string): Promise<void> {
    const confirmed = await this.dialogs.confirm({ title: this.i18n.t('cfg.remove.title', { name: target }), message: this.i18n.t('cfg.remove.body'), confirm: this.i18n.t('cfg.remove'), cancel: this.i18n.t('common.cancel'), danger: true });
    if (confirmed) {
      await this.forget(subsystem, target, this.i18n.t('cfg.remove.done', { name: target }));
    }
  }

  private async forget(subsystem: string, target: string, done: string): Promise<void> {
    try {
      const needsRestart = await this.admin.resetConfig(target ? `${subsystem}:${target}` : subsystem);
      this.restart.update((value) => value || needsRestart);
      this.toasts.success(done);
      await this.load();
    } catch (error) {
      this.toasts.error(error);
    }
  }

  protected openHistory(): void {
    this.historyOpen.set(true);
  }

  protected async restore(entry: ConfigHistoryEntry): Promise<void> {
    const confirmed = await this.dialogs.confirm({
      title: this.i18n.t('cfg.history.confirm.title'),
      message: this.i18n.t('cfg.history.confirm.body', { time: this.i18n.date(entry.createTime) }),
      confirm: this.i18n.t('cfg.history.restore'),
      cancel: this.i18n.t('common.cancel'),
    });
    if (!confirmed) {
      return;
    }
    try {
      await this.admin.restoreConfig(entry.restoreId);
      // A restored configuration is saved at once, and the server uses it from its next start.
      this.restart.set(true);
      this.toasts.success(this.i18n.t('cfg.history.done'));
      this.historyOpen.set(false);
      await this.load();
    } catch (error) {
      this.toasts.error(error);
    }
  }
}

/** The control of a field (the field already holds it). */
function control(field: Field): Control {
  return field.control;
}
