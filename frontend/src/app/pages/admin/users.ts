import { ChangeDetectionStrategy, Component, OnInit, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { AdminService, UserInfo } from '../../core/admin.service';
import { formatDate } from '../../core/format';
import { ToastService } from '../../core/toast.service';

interface UserRow extends UserInfo {
  accessKey: string;
}

@Component({
  selector: 'app-users',
  imports: [FormsModule],
  changeDetection: ChangeDetectionStrategy.OnPush,
  template: `
    <div class="page">
      <div class="page-head"><div class="grow"><h1>Users</h1><p class="muted">The users of the deployment and the policy each one has.</p></div></div>

      <form class="card" (ngSubmit)="create()">
        <h2>New user</h2>
        <div class="row">
          <input name="accessKey" [(ngModel)]="accessKey" placeholder="access key" aria-label="Access key" autocomplete="off" />
          <input name="secretKey" type="password" [(ngModel)]="secretKey" placeholder="secret key (8 or more characters)" aria-label="Secret key" autocomplete="new-password" />
          <button class="btn primary" type="submit" [disabled]="!accessKey.trim() || secretKey.length < 8">Create user</button>
        </div>
      </form>

      @if (loading()) {
        <p class="muted"><span class="spinner"></span> Loading…</p>
      } @else if (rows().length === 0) {
        <div class="card empty">No users besides the root user.</div>
      } @else {
        <table>
          <thead><tr><th>Access key</th><th>Status</th><th>Policy</th><th>Groups</th><th>Updated</th><th></th></tr></thead>
          <tbody>
            @for (row of rows(); track row.accessKey) {
              <tr>
                <td class="mono">{{ row.accessKey }}</td>
                <td><span class="badge" [class.ok]="row.status === 'enabled'" [class.bad]="row.status !== 'enabled'">{{ row.status }}</span></td>
                <td>
                  <select [ngModel]="row.policyName ?? ''" (ngModelChange)="attach(row, $event)" [attr.aria-label]="'Policy of ' + row.accessKey">
                    <option value="">(none)</option>
                    @for (name of policies(); track name) { <option [value]="name">{{ name }}</option> }
                  </select>
                </td>
                <td class="muted">{{ (row.memberOf ?? []).join(', ') || '–' }}</td>
                <td class="muted nowrap">{{ date(row.updatedAt) }}</td>
                <td class="actions">
                  <button class="btn small" type="button" (click)="toggle(row)">{{ row.status === 'enabled' ? 'Disable' : 'Enable' }}</button>
                  <button class="btn small danger" type="button" (click)="remove(row)">Delete</button>
                </td>
              </tr>
            }
          </tbody>
        </table>
      }
    </div>
  `,
})
export class Users implements OnInit {
  private readonly admin = inject(AdminService);
  private readonly toasts = inject(ToastService);

  protected readonly rows = signal<UserRow[]>([]);
  protected readonly policies = signal<string[]>([]);
  protected readonly loading = signal(true);
  protected accessKey = '';
  protected secretKey = '';
  protected readonly date = formatDate;

  ngOnInit(): void {
    void this.load();
  }

  protected async load(): Promise<void> {
    this.loading.set(true);
    try {
      const [users, policies] = await Promise.all([this.admin.users(), this.admin.policies()]);
      this.rows.set(Object.entries(users ?? {}).map(([accessKey, info]) => ({ accessKey, ...info })).sort((a, b) => a.accessKey.localeCompare(b.accessKey)));
      this.policies.set(Object.keys(policies ?? {}).sort());
    } catch (error) {
      this.toasts.error(error);
    } finally {
      this.loading.set(false);
    }
  }

  protected async create(): Promise<void> {
    try {
      await this.admin.addUser(this.accessKey.trim(), this.secretKey);
      this.toasts.success(`User ${this.accessKey.trim()} created`);
      this.accessKey = '';
      this.secretKey = '';
      await this.load();
    } catch (error) {
      this.toasts.error(error);
    }
  }

  protected async attach(row: UserRow, policy: string): Promise<void> {
    try {
      await this.admin.mapPolicy(policy, row.accessKey, false);
      this.toasts.success(policy ? `${policy} attached to ${row.accessKey}` : `The policy of ${row.accessKey} detached`);
      await this.load();
    } catch (error) {
      this.toasts.error(error);
      await this.load();
    }
  }

  protected async toggle(row: UserRow): Promise<void> {
    try {
      await this.admin.setUserStatus(row.accessKey, row.status !== 'enabled');
      await this.load();
    } catch (error) {
      this.toasts.error(error);
    }
  }

  protected async remove(row: UserRow): Promise<void> {
    if (!confirm(`Delete the user ${row.accessKey}?`)) {
      return;
    }
    try {
      await this.admin.removeUser(row.accessKey);
      this.toasts.success(`User ${row.accessKey} deleted`);
      await this.load();
    } catch (error) {
      this.toasts.error(error);
    }
  }
}
