import { ChangeDetectionStrategy, Component, OnInit, computed, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { AdminService, GroupInfo } from '../core/admin.service';
import { DialogService } from '../core/dialog.service';
import { I18n, TranslatePipe } from '../core/i18n';
import { ToastService } from '../core/toast.service';
import { Dropdown } from '../shared/dropdown';
import { Icon } from '../shared/icon';
import { Modal } from '../shared/modal';
import { PickList } from '../shared/pick-list';
import { policyChoices, policyLabel, splitNames } from './policy-labels';

interface GroupRow extends GroupInfo {
  members: string[];
  policies: string[];
}

interface Form {
  mode: 'create' | 'edit';
  name: string;
  members: string[];
  policies: string[];
  initialMembers: string[];
  initialPolicies: string[];
}

/** The rule for a group name: 1 to 64 letters, digits and . _ - @ + = */
export function groupNameProblem(name: string): boolean {
  return !/^[A-Za-z0-9._@+=-]{1,64}$/.test(name);
}

/** Groups of users that share permissions. */
@Component({
  selector: 'app-groups-page',
  imports: [Dropdown, FormsModule, Icon, Modal, PickList, TranslatePipe],
  changeDetection: ChangeDetectionStrategy.OnPush,
  styles: `
    .chips { display: flex; gap: var(--s1); flex-wrap: wrap; }
    .muted-cell { color: var(--text-3); }
    .name { display: flex; align-items: center; gap: var(--s3); }
    .icon { display: grid; place-items: center; width: 2rem; height: 2rem; border-radius: var(--r-sm); background: var(--accent-soft); color: var(--accent); flex: none; }
    tr.off .name, tr.off .chips { opacity: 0.6; }
  `,
  template: `
    <div class="page">
      <div class="page-head">
        <div>
          <h1>{{ 'groups.title' | t }}</h1>
          <p>{{ 'groups.subtitle' | t }}</p>
        </div>
        <div class="row">
          <div class="search">
            <app-icon class="ico" name="search" [size]="16" />
            <input class="input" type="search" [placeholder]="'groups.search' | t" [attr.aria-label]="'groups.search' | t" [ngModel]="query()" (ngModelChange)="query.set($event)" />
          </div>
          <button type="button" class="btn primary" (click)="openCreate()"><app-icon name="plus" [size]="16" />{{ 'groups.add' | t }}</button>
        </div>
      </div>

      @if (loading() && rows().length === 0) {
        <span class="skeleton" style="height: 10rem"></span>
      } @else if (rows().length === 0) {
        <div class="card empty">
          <app-icon class="ico-big" name="users" [size]="44" />
          <h3>{{ 'groups.empty.title' | t }}</h3>
          <p>{{ 'groups.empty.body' | t }}</p>
          <button type="button" class="btn primary" (click)="openCreate()"><app-icon name="plus" [size]="16" />{{ 'groups.add' | t }}</button>
        </div>
      } @else {
        <div class="table-wrap">
          <table class="table">
            <thead>
              <tr>
                <th>{{ 'groups.col.name' | t }}</th>
                <th>{{ 'groups.col.members' | t }}</th>
                <th>{{ 'groups.col.permissions' | t }}</th>
                <th>{{ 'common.status' | t }}</th>
                <th class="actions"><span class="sr-only">{{ 'common.actions' | t }}</span></th>
              </tr>
            </thead>
            <tbody>
              @for (row of shown(); track row.name) {
                <tr [class.off]="row.status !== 'enabled'">
                  <td>
                    <div class="name">
                      <span class="icon" aria-hidden="true"><app-icon name="users" [size]="16" /></span>
                      <button type="button" class="link" (click)="openEdit(row)"><strong>{{ row.name }}</strong></button>
                    </div>
                  </td>
                  <td>
                    <div class="chips">
                      @for (member of row.members.slice(0, 3); track member) {
                        <span class="badge">{{ member }}</span>
                      }
                      @if (row.members.length > 3) {
                        <span class="badge">+{{ row.members.length - 3 }}</span>
                      } @else if (row.members.length === 0) {
                        <span class="muted-cell">{{ 'groups.noMembers' | t }}</span>
                      }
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
                  <td><span class="badge" [class.ok]="row.status === 'enabled'" [class.warn]="row.status !== 'enabled'">{{ (row.status === 'enabled' ? 'users.status.active' : 'users.status.disabled') | t }}</span></td>
                  <td class="actions">
                    <app-dropdown [label]="'common.more' | t" [iconOnly]="true" align="end">
                      <ng-container trigger><app-icon name="more" [size]="18" /></ng-container>
                      <button type="button" (click)="openEdit(row)"><app-icon name="pencil" [size]="16" />{{ 'users.edit' | t }}</button>
                      <button type="button" (click)="toggle(row)">
                        <app-icon [name]="row.status === 'enabled' ? 'lock' : 'check'" [size]="16" />{{ (row.status === 'enabled' ? 'groups.disable' : 'groups.enable') | t }}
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

    <app-modal [open]="form() !== null" [title]="form()?.mode === 'create' ? ('groups.create.title' | t) : ('groups.edit.title' | t: { name: form()?.name ?? '' })" [description]="form()?.mode === 'create' ? ('groups.create.desc' | t) : ''" (closed)="form.set(null)">
      @if (form(); as f) {
        <form class="stack" id="group-form" (ngSubmit)="save()">
          @if (f.mode === 'create') {
            <div class="field">
              <label for="group-name">{{ 'groups.field.name' | t }}</label>
              <input id="group-name" name="name" class="input" [ngModel]="f.name" (ngModelChange)="patch({ name: $event })" autocomplete="off" autocapitalize="off" spellcheck="false" required />
              <span class="hint" [class.error]="nameError()">{{ nameError() || ('groups.field.nameHint' | t) }}</span>
            </div>
          }
          <div class="field">
            <span class="label">{{ 'groups.field.members' | t }}</span>
            <app-pick-list [choices]="userOptions()" [selected]="f.members" (selectedChange)="patch({ members: $event })" [label]="'groups.field.members' | t" [empty]="'groups.noUsers' | t" />
            @if (f.mode === 'create') {
              <span class="hint">{{ 'groups.field.membersHint' | t }}</span>
            }
          </div>
          <div class="field">
            <span class="label">{{ 'users.field.permissions' | t }}</span>
            <app-pick-list [choices]="policyOptions()" [selected]="f.policies" (selectedChange)="patch({ policies: $event })" [label]="'users.field.permissions' | t" [empty]="'users.noPolicies' | t" />
          </div>
        </form>
      }
      <ng-container footer>
        <button type="button" class="btn" (click)="form.set(null)">{{ 'common.cancel' | t }}</button>
        <button type="submit" form="group-form" class="btn primary" [disabled]="busy() || !valid()">
          @if (busy()) {
            <span class="spinner"></span>
          }
          {{ (form()?.mode === 'create' ? 'common.create' : 'common.save') | t }}
        </button>
      </ng-container>
    </app-modal>
  `,
})
export class GroupsPage implements OnInit {
  private readonly admin = inject(AdminService);
  private readonly toasts = inject(ToastService);
  private readonly dialogs = inject(DialogService);
  protected readonly i18n = inject(I18n);

  protected readonly rows = signal<GroupRow[]>([]);
  private readonly policies = signal<string[]>([]);
  private readonly users = signal<string[]>([]);
  protected readonly loading = signal(true);
  protected readonly query = signal('');
  protected readonly form = signal<Form | null>(null);
  protected readonly busy = signal(false);

  protected readonly shown = computed(() => {
    const query = this.query().trim().toLowerCase();
    return query ? this.rows().filter((row) => row.name.toLowerCase().includes(query)) : this.rows();
  });
  protected readonly policyOptions = computed(() => policyChoices(this.i18n, this.policies()));
  protected readonly userOptions = computed(() => this.users().map((name) => ({ value: name, label: name })));

  protected readonly nameError = computed(() => {
    const form = this.form();
    if (!form || form.mode !== 'create' || form.name === '') {
      return '';
    }
    if (groupNameProblem(form.name)) {
      return this.i18n.t('groups.err.name');
    }
    return this.rows().some((row) => row.name === form.name) ? this.i18n.t('groups.err.nameTaken') : '';
  });
  protected readonly valid = computed(() => {
    const form = this.form();
    return !!form && (form.mode === 'edit' || (form.name !== '' && !this.nameError() && form.members.length > 0));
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
      const [names, policies, users] = await Promise.all([this.admin.groups(), this.admin.policies(), this.admin.users()]);
      const groups = await Promise.all([...(names ?? [])].sort().map((name) => this.admin.group(name)));
      this.rows.set(groups.map((group) => ({ ...group, members: group.members ?? [], policies: splitNames(group.policy) })));
      this.policies.set(Object.keys(policies ?? {}));
      this.users.set(Object.keys(users ?? {}).sort());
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
    this.form.set({ mode: 'create', name: '', members: [], policies: [], initialMembers: [], initialPolicies: [] });
  }

  protected openEdit(row: GroupRow): void {
    this.form.set({ mode: 'edit', name: row.name, members: row.members, policies: row.policies, initialMembers: row.members, initialPolicies: row.policies });
  }

  protected async save(): Promise<void> {
    const form = this.form();
    if (!form || !this.valid()) {
      return;
    }
    this.busy.set(true);
    try {
      const added = form.members.filter((member) => !form.initialMembers.includes(member));
      const dropped = form.initialMembers.filter((member) => !form.members.includes(member));
      if (added.length > 0) {
        await this.admin.updateGroupMembers(form.name, added, false);
      }
      if (dropped.length > 0) {
        await this.admin.updateGroupMembers(form.name, dropped, true);
      }
      if (form.policies.slice().sort().join(',') !== form.initialPolicies.slice().sort().join(',')) {
        await this.admin.mapPolicy(form.policies.join(','), form.name, true);
      }
      this.toasts.success(this.i18n.t(form.mode === 'create' ? 'groups.created' : 'groups.saved', { name: form.name }));
      this.form.set(null);
    } catch (error) {
      this.toasts.error(error);
    } finally {
      this.busy.set(false);
      await this.load();
    }
  }

  protected async toggle(row: GroupRow): Promise<void> {
    const enable = row.status !== 'enabled';
    try {
      await this.admin.setGroupStatus(row.name, enable);
      this.toasts.success(this.i18n.t(enable ? 'groups.nowEnabled' : 'groups.nowDisabled', { name: row.name }));
    } catch (error) {
      this.toasts.error(error);
    }
    await this.load();
  }

  /** The server deletes a group that has no members left, so the members are removed first. */
  protected async remove(row: GroupRow): Promise<void> {
    const confirmed = await this.dialogs.confirm({
      title: this.i18n.t('groups.delete.title', { name: row.name }),
      message: this.i18n.t('groups.delete.body'),
      confirm: this.i18n.t('common.delete'),
      cancel: this.i18n.t('common.cancel'),
      danger: true,
    });
    if (!confirmed) {
      return;
    }
    try {
      if (row.members.length > 0) {
        await this.admin.updateGroupMembers(row.name, row.members, true);
      }
      await this.admin.updateGroupMembers(row.name, [], true);
      this.toasts.success(this.i18n.t('groups.deleted', { name: row.name }));
    } catch (error) {
      this.toasts.error(error);
    }
    await this.load();
  }
}
