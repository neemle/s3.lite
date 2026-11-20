import { ChangeDetectionStrategy, Component, OnInit, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { AdminService, GroupInfo } from '../../core/admin.service';
import { formatDate } from '../../core/format';
import { ToastService } from '../../core/toast.service';

@Component({
  selector: 'app-groups',
  imports: [FormsModule],
  changeDetection: ChangeDetectionStrategy.OnPush,
  template: `
    <div class="page">
      <div class="page-head"><div class="grow"><h1>Groups</h1><p class="muted">A group has members and a policy that its members share.</p></div></div>

      <form class="card" (ngSubmit)="create()">
        <h2>New group</h2>
        <div class="row">
          <input name="group" [(ngModel)]="group" placeholder="group name" aria-label="Group name" autocomplete="off" />
          <input name="member" [(ngModel)]="firstMember" placeholder="first member (a user)" aria-label="First member" autocomplete="off" />
          <button class="btn primary" type="submit" [disabled]="!group.trim() || !firstMember.trim()">Create group</button>
        </div>
      </form>

      @if (loading()) {
        <p class="muted"><span class="spinner"></span> Loading…</p>
      } @else if (rows().length === 0) {
        <div class="card empty">No groups.</div>
      } @else {
        @for (row of rows(); track row.name) {
          <div class="card">
            <div class="row">
              <h2 class="grow">{{ row.name }}</h2>
              <span class="badge" [class.ok]="row.status === 'enabled'" [class.bad]="row.status !== 'enabled'">{{ row.status }}</span>
              <button class="btn small" type="button" (click)="toggle(row)">{{ row.status === 'enabled' ? 'Disable' : 'Enable' }}</button>
              <button class="btn small danger" type="button" (click)="remove(row)">Delete</button>
            </div>
            <p class="muted">Updated {{ date(row.updatedAt) }}</p>
            <div class="row">
              <label>Policy
                <select [ngModel]="row.policy ?? ''" (ngModelChange)="attach(row, $event)" [attr.aria-label]="'Policy of ' + row.name">
                  <option value="">(none)</option>
                  @for (name of policies(); track name) { <option [value]="name">{{ name }}</option> }
                </select>
              </label>
            </div>
            <h2 style="margin-top: 12px">Members</h2>
            <div class="row">
              @for (member of row.members ?? []; track member) {
                <span class="badge">{{ member }} <button class="btn small" type="button" (click)="dropMember(row, member)" [attr.aria-label]="'Remove ' + member">×</button></span>
              } @empty {
                <span class="muted">No members.</span>
              }
            </div>
            <form class="row" style="margin-top: 8px" (ngSubmit)="addMember(row)">
              <input [name]="'new-' + row.name" [(ngModel)]="newMembers[row.name]" placeholder="add a user" [attr.aria-label]="'New member of ' + row.name" autocomplete="off" />
              <button class="btn small" type="submit" [disabled]="!newMembers[row.name]?.trim()">Add</button>
            </form>
          </div>
        }
      }
    </div>
  `,
})
export class Groups implements OnInit {
  private readonly admin = inject(AdminService);
  private readonly toasts = inject(ToastService);

  protected readonly rows = signal<GroupInfo[]>([]);
  protected readonly policies = signal<string[]>([]);
  protected readonly loading = signal(true);
  protected group = '';
  protected firstMember = '';
  protected newMembers: Record<string, string> = {};
  protected readonly date = formatDate;

  ngOnInit(): void {
    void this.load();
  }

  protected async load(): Promise<void> {
    this.loading.set(true);
    try {
      const [names, policies] = await Promise.all([this.admin.groups(), this.admin.policies()]);
      this.rows.set(await Promise.all((names ?? []).sort().map((name) => this.admin.group(name))));
      this.policies.set(Object.keys(policies ?? {}).sort());
    } catch (error) {
      this.toasts.error(error);
    } finally {
      this.loading.set(false);
    }
  }

  protected async create(): Promise<void> {
    await this.run(() => this.admin.updateGroupMembers(this.group.trim(), [this.firstMember.trim()], false), `Group ${this.group.trim()} created`);
    this.group = '';
    this.firstMember = '';
  }

  protected addMember(row: GroupInfo): Promise<void> {
    const member = this.newMembers[row.name]?.trim() ?? '';
    this.newMembers[row.name] = '';
    return this.run(() => this.admin.updateGroupMembers(row.name, [member], false), `${member} added to ${row.name}`);
  }

  protected dropMember(row: GroupInfo, member: string): Promise<void> {
    return this.run(() => this.admin.updateGroupMembers(row.name, [member], true), `${member} removed from ${row.name}`);
  }

  protected attach(row: GroupInfo, policy: string): Promise<void> {
    return this.run(() => this.admin.mapPolicy(policy, row.name, true), policy ? `${policy} attached to ${row.name}` : `The policy of ${row.name} detached`);
  }

  protected toggle(row: GroupInfo): Promise<void> {
    return this.run(() => this.admin.setGroupStatus(row.name, row.status !== 'enabled'), `${row.name} ${row.status === 'enabled' ? 'disabled' : 'enabled'}`);
  }

  /** A group goes away when its members are removed and none are left: the server only deletes an empty group. */
  protected async remove(row: GroupInfo): Promise<void> {
    if (!confirm(`Delete the group ${row.name}? Its members stay as users.`)) {
      return;
    }
    await this.run(async () => {
      if ((row.members ?? []).length > 0) {
        await this.admin.updateGroupMembers(row.name, row.members ?? [], true);
      }
      await this.admin.updateGroupMembers(row.name, [], true);
    }, `Group ${row.name} deleted`);
  }

  private async run(action: () => Promise<void>, done: string): Promise<void> {
    try {
      await action();
      this.toasts.success(done);
    } catch (error) {
      this.toasts.error(error);
    }
    await this.load();
  }
}
