import { ChangeDetectionStrategy, Component, OnInit, computed, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { AdminService, UserInfo } from '../core/admin.service';
import { DialogService } from '../core/dialog.service';
import { I18n, TranslatePipe } from '../core/i18n';
import { ToastService } from '../core/toast.service';
import { Dropdown } from '../shared/dropdown';
import { Icon } from '../shared/icon';
import { Modal } from '../shared/modal';
import { PickList } from '../shared/pick-list';
import { policyChoices, policyLabel, splitNames } from './policy-labels';
import { generateSecret } from './secret';

interface UserRow extends UserInfo {
  accessKey: string;
  policies: string[];
  groups: string[];
}

interface Form {
  mode: 'create' | 'edit';
  name: string;
  enabled: boolean;
  password: string;
  showPassword: boolean;
  policies: string[];
  groups: string[];
  initialPolicies: string[];
  initialGroups: string[];
}

/** The rule for a user name: 3 to 64 letters, digits and . _ - @ + = */
export function userNameProblem(name: string): boolean {
  return !/^[A-Za-z0-9._@+=-]{3,64}$/.test(name);
}

/** The people and applications that can sign in, with what each may do. */
@Component({
  selector: 'app-users-page',
  imports: [Dropdown, FormsModule, Icon, Modal, PickList, TranslatePipe],
  changeDetection: ChangeDetectionStrategy.OnPush,
  styles: `
    .person { display: flex; align-items: center; gap: var(--s3); min-width: 0; }
    .avatar { display: grid; place-items: center; width: 2rem; height: 2rem; border-radius: 50%; background: var(--accent-soft); color: var(--accent); font-weight: 600; flex: none; text-transform: uppercase; }
    .person strong { overflow-wrap: anywhere; }
    .chips { display: flex; gap: var(--s1); flex-wrap: wrap; }
    .muted-cell { color: var(--text-3); }
    .password { display: flex; gap: var(--s2); }
    .password .input { flex: 1; min-width: 0; }
    tr.off td:first-child, tr.off .chips { opacity: 0.6; }
  `,
  template: `
    <div class="page">
      <div class="page-head">
        <div>
          <h1>{{ 'users.title' | t }}</h1>
          <p>{{ 'users.subtitle' | t }}</p>
        </div>
        <div class="row">
          <div class="search">
            <app-icon class="ico" name="search" [size]="16" />
            <input class="input" type="search" [placeholder]="'users.search' | t" [attr.aria-label]="'users.search' | t" [ngModel]="query()" (ngModelChange)="query.set($event)" />
          </div>
          <button type="button" class="btn primary" (click)="openCreate()"><app-icon name="plus" [size]="16" />{{ 'users.add' | t }}</button>
        </div>
      </div>

      @if (loading() && rows().length === 0) {
        <span class="skeleton" style="height: 12rem"></span>
      } @else if (rows().length === 0) {
        <div class="card empty">
          <app-icon class="ico-big" name="user" [size]="44" />
          <h3>{{ 'users.empty.title' | t }}</h3>
          <p>{{ 'users.empty.body' | t }}</p>
          <button type="button" class="btn primary" (click)="openCreate()"><app-icon name="plus" [size]="16" />{{ 'users.add' | t }}</button>
        </div>
      } @else {
        <div class="table-wrap">
          <table class="table">
            <thead>
              <tr>
                <th>{{ 'users.col.name' | t }}</th>
                <th>{{ 'users.col.permissions' | t }}</th>
                <th>{{ 'users.col.groups' | t }}</th>
                <th>{{ 'common.status' | t }}</th>
                <th class="actions"><span class="sr-only">{{ 'common.actions' | t }}</span></th>
              </tr>
            </thead>
            <tbody>
              @for (row of shown(); track row.accessKey) {
                <tr [class.off]="row.status !== 'enabled'">
                  <td>
                    <div class="person">
                      <span class="avatar" aria-hidden="true">{{ row.accessKey.charAt(0) }}</span>
                      <button type="button" class="link" (click)="openEdit(row)"><strong>{{ row.accessKey }}</strong></button>
                    </div>
                  </td>
                  <td>
                    <div class="chips">
                      @for (policy of row.policies; track policy) {
                        <span class="badge accent">{{ label(policy) }}</span>
                      } @empty {
                        <span class="muted-cell">{{ 'users.noPermissions' | t }}</span>
                      }
                    </div>
                  </td>
                  <td>
                    <div class="chips">
                      @for (group of row.groups; track group) {
                        <span class="badge">{{ group }}</span>
                      } @empty {
                        <span class="muted-cell">–</span>
                      }
                    </div>
                  </td>
                  <td><span class="badge" [class.ok]="row.status === 'enabled'" [class.warn]="row.status !== 'enabled'">{{ (row.status === 'enabled' ? 'users.status.active' : 'users.status.disabled') | t }}</span></td>
                  <td class="actions">
                    <app-dropdown [label]="'common.more' | t" [iconOnly]="true" align="end">
                      <ng-container trigger><app-icon name="more" [size]="18" /></ng-container>
                      <button type="button" (click)="openEdit(row)"><app-icon name="pencil" [size]="16" />{{ 'users.edit' | t }}</button>
                      <button type="button" (click)="toggle(row)">
                        <app-icon [name]="row.status === 'enabled' ? 'lock' : 'check'" [size]="16" />{{ (row.status === 'enabled' ? 'users.disable' : 'users.enable') | t }}
                      </button>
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

    <app-modal [open]="form() !== null" [title]="form()?.mode === 'create' ? ('users.create.title' | t) : ('users.edit.title' | t: { name: form()?.name ?? '' })" [description]="form()?.mode === 'create' ? ('users.create.desc' | t) : ''" (closed)="form.set(null)">
      @if (form(); as f) {
        <form class="stack" id="user-form" (ngSubmit)="save()">
          @if (f.mode === 'create') {
            <div class="field">
              <label for="user-name">{{ 'users.field.name' | t }}</label>
              <input id="user-name" name="name" class="input" [ngModel]="f.name" (ngModelChange)="patch({ name: $event })" autocomplete="off" autocapitalize="off" spellcheck="false" required />
              <span class="hint" [class.error]="nameError()">{{ nameError() || ('users.field.nameHint' | t) }}</span>
            </div>
          }
          <div class="field">
            <label for="user-password">{{ (f.mode === 'create' ? 'users.field.password' : 'users.field.newPassword') | t }}</label>
            <div class="password">
              <input id="user-password" name="password" class="input mono" [type]="f.showPassword ? 'text' : 'password'" [ngModel]="f.password" (ngModelChange)="patch({ password: $event })" autocomplete="new-password" />
              <button type="button" class="btn icon" [attr.aria-label]="(f.showPassword ? 'users.hide' : 'users.show') | t" [title]="(f.showPassword ? 'users.hide' : 'users.show') | t" (click)="patch({ showPassword: !f.showPassword })">
                <app-icon [name]="f.showPassword ? 'eye-off' : 'eye'" [size]="16" />
              </button>
              <button type="button" class="btn" (click)="generate()">{{ 'users.generate' | t }}</button>
            </div>
            <span class="hint" [class.error]="passwordError()">{{ passwordError() || ((f.mode === 'create' ? 'users.field.passwordHint' : 'users.field.newPasswordHint') | t) }}</span>
          </div>
          <div class="field">
            <span class="label">{{ 'users.field.permissions' | t }}</span>
            <app-pick-list [choices]="policyOptions()" [selected]="f.policies" (selectedChange)="patch({ policies: $event })" [label]="'users.field.permissions' | t" [empty]="'users.noPolicies' | t" />
            <span class="hint">{{ 'users.field.permissionsHint' | t }}</span>
          </div>
          <div class="field">
            <span class="label">{{ 'users.field.groups' | t }}</span>
            <app-pick-list [choices]="groupOptions()" [selected]="f.groups" (selectedChange)="patch({ groups: $event })" [label]="'users.field.groups' | t" [empty]="'users.noGroups' | t" />
            <span class="hint">{{ 'users.field.groupsHint' | t }}</span>
          </div>
        </form>
      }
      <ng-container footer>
        <button type="button" class="btn" (click)="form.set(null)">{{ 'common.cancel' | t }}</button>
        <button type="submit" form="user-form" class="btn primary" [disabled]="busy() || !valid()">
          @if (busy()) {
            <span class="spinner"></span>
          }
          {{ (form()?.mode === 'create' ? 'common.create' : 'common.save') | t }}
        </button>
      </ng-container>
    </app-modal>
  `,
})
export class UsersPage implements OnInit {
  private readonly admin = inject(AdminService);
  private readonly toasts = inject(ToastService);
  private readonly dialogs = inject(DialogService);
  protected readonly i18n = inject(I18n);

  protected readonly rows = signal<UserRow[]>([]);
  private readonly policies = signal<string[]>([]);
  private readonly groups = signal<string[]>([]);
  protected readonly loading = signal(true);
  protected readonly query = signal('');
  protected readonly form = signal<Form | null>(null);
  protected readonly busy = signal(false);

  protected readonly shown = computed(() => {
    const query = this.query().trim().toLowerCase();
    return query ? this.rows().filter((row) => row.accessKey.toLowerCase().includes(query)) : this.rows();
  });
  protected readonly policyOptions = computed(() => policyChoices(this.i18n, this.policies()));
  protected readonly groupOptions = computed(() => this.groups().map((name) => ({ value: name, label: name })));

  protected readonly nameError = computed(() => {
    const form = this.form();
    if (!form || form.mode !== 'create' || form.name === '') {
      return '';
    }
    if (userNameProblem(form.name)) {
      return this.i18n.t('users.err.name');
    }
    return this.rows().some((row) => row.accessKey === form.name) ? this.i18n.t('users.err.nameTaken') : '';
  });
  protected readonly passwordError = computed(() => {
    const form = this.form();
    return form && form.password !== '' && form.password.length < 8 ? this.i18n.t('users.err.password') : '';
  });
  protected readonly valid = computed(() => {
    const form = this.form();
    if (!form || this.passwordError()) {
      return false;
    }
    return form.mode === 'edit' || (form.name !== '' && !this.nameError() && form.password.length >= 8);
  });

  ngOnInit(): void {
    void this.load();
  }

  protected label(policy: string): string {
    return policyLabel(this.i18n, policy);
  }

  protected async load(): Promise<void> {
    this.loading.set(true);
    try {
      const [users, policies, groups] = await Promise.all([this.admin.users(), this.admin.policies(), this.admin.groups()]);
      this.rows.set(
        Object.entries(users ?? {})
          .map(([accessKey, info]) => ({ accessKey, ...info, policies: splitNames(info.policyName), groups: info.memberOf ?? [] }))
          .sort((a, b) => a.accessKey.localeCompare(b.accessKey)),
      );
      this.policies.set(Object.keys(policies ?? {}));
      this.groups.set([...(groups ?? [])].sort());
    } catch (error) {
      this.toasts.error(error);
    } finally {
      this.loading.set(false);
    }
  }

  protected patch(change: Partial<Form>): void {
    this.form.update((form) => (form ? { ...form, ...change } : form));
  }

  protected generate(): void {
    this.patch({ password: generateSecret(), showPassword: true });
  }

  protected openCreate(): void {
    this.form.set({ mode: 'create', name: '', enabled: true, password: '', showPassword: false, policies: [], groups: [], initialPolicies: [], initialGroups: [] });
  }

  protected openEdit(row: UserRow): void {
    this.form.set({ mode: 'edit', name: row.accessKey, enabled: row.status === 'enabled', password: '', showPassword: false, policies: row.policies, groups: row.groups, initialPolicies: row.policies, initialGroups: row.groups });
  }

  protected async save(): Promise<void> {
    const form = this.form();
    if (!form || !this.valid()) {
      return;
    }
    this.busy.set(true);
    try {
      if (form.mode === 'create' || form.password !== '') {
        await this.admin.addUser(form.name, form.password, form.enabled);
      }
      if (form.policies.slice().sort().join(',') !== form.initialPolicies.slice().sort().join(',')) {
        await this.admin.mapPolicy(form.policies.join(','), form.name, false);
      }
      for (const group of form.groups.filter((name) => !form.initialGroups.includes(name))) {
        await this.admin.updateGroupMembers(group, [form.name], false);
      }
      for (const group of form.initialGroups.filter((name) => !form.groups.includes(name))) {
        await this.admin.updateGroupMembers(group, [form.name], true);
      }
      this.toasts.success(this.i18n.t(form.mode === 'create' ? 'users.created' : 'users.saved', { name: form.name }));
      this.form.set(null);
    } catch (error) {
      this.toasts.error(error);
    } finally {
      this.busy.set(false);
      await this.load();
    }
  }

  protected async toggle(row: UserRow): Promise<void> {
    const enable = row.status !== 'enabled';
    try {
      await this.admin.setUserStatus(row.accessKey, enable);
      this.toasts.success(this.i18n.t(enable ? 'users.nowEnabled' : 'users.nowDisabled', { name: row.accessKey }));
    } catch (error) {
      this.toasts.error(error);
    }
    await this.load();
  }

  protected async remove(row: UserRow): Promise<void> {
    const confirmed = await this.dialogs.confirm({
      title: this.i18n.t('users.delete.title', { name: row.accessKey }),
      message: this.i18n.t('users.delete.body'),
      confirm: this.i18n.t('common.delete'),
      cancel: this.i18n.t('common.cancel'),
      danger: true,
    });
    if (!confirmed) {
      return;
    }
    try {
      await this.admin.removeUser(row.accessKey);
      this.toasts.success(this.i18n.t('users.deleted', { name: row.accessKey }));
    } catch (error) {
      this.toasts.error(error);
    }
    await this.load();
  }
}
