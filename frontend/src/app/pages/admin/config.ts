import { ChangeDetectionStrategy, Component, OnInit, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { AdminService, ConfigHistoryEntry, ConfigLine } from '../../core/admin.service';
import { formatDate } from '../../core/format';
import { ToastService } from '../../core/toast.service';

@Component({
  selector: 'app-config',
  imports: [FormsModule],
  changeDetection: ChangeDetectionStrategy.OnPush,
  template: `
    <div class="page">
      <div class="page-head"><div class="grow"><h1>Configuration</h1><p class="muted">One line for each subsystem. Edit a line and save it; a subsystem at its defaults is shown commented.</p></div></div>

      @if (restart()) {
        <div class="card" role="status"><strong class="warn">The server must be restarted for the change to take effect.</strong></div>
      }

      @if (loading()) {
        <p class="muted"><span class="spinner"></span> Loading…</p>
      } @else {
        @for (line of lines(); track line.text) {
          <div class="card">
            <div class="row">
              <h2 class="grow">{{ line.subsystem }}@if (line.target) {<span class="muted">:{{ line.target }}</span>}</h2>
              @if (line.commented) { <span class="badge">defaults</span> }
              @if (editing() === line.text) {
                <button class="btn small primary" type="button" (click)="save()">Save</button>
                <button class="btn small" type="button" (click)="editing.set('')">Cancel</button>
              } @else {
                <button class="btn small" type="button" (click)="edit(line)">Edit</button>
              }
            </div>
            @if (editing() === line.text) {
              <textarea [(ngModel)]="draft" [attr.aria-label]="'Line of ' + line.subsystem" rows="3" spellcheck="false"></textarea>
            } @else if (line.pairs.length) {
              <p class="mono">
                @for (pair of line.pairs; track pair.key) { <span class="nowrap"><span class="muted">{{ pair.key }}=</span>{{ pair.value }}</span>{{ ' ' }} }
              </p>
            } @else {
              <p class="muted">No keys are set.</p>
            }
          </div>
        }

        <div class="card">
          <h2>History</h2>
          @if (history().length === 0) {
            <p class="muted">No changes were saved yet.</p>
          } @else {
            <table>
              <thead><tr><th>Saved</th><th>Change</th><th></th></tr></thead>
              <tbody>
                @for (entry of history(); track entry.restoreId) {
                  <tr>
                    <td class="muted nowrap">{{ date(entry.createTime) }}</td>
                    <td class="mono">{{ entry.data }}</td>
                    <td class="actions"><button class="btn small" type="button" (click)="restore(entry)">Restore</button></td>
                  </tr>
                }
              </tbody>
            </table>
          }
        </div>
      }
    </div>
  `,
})
export class Config implements OnInit {
  private readonly admin = inject(AdminService);
  private readonly toasts = inject(ToastService);

  protected readonly lines = signal<ConfigLine[]>([]);
  protected readonly history = signal<ConfigHistoryEntry[]>([]);
  protected readonly loading = signal(true);
  protected readonly restart = signal(false);
  protected readonly editing = signal('');
  protected draft = '';
  protected readonly date = formatDate;

  ngOnInit(): void {
    void this.load();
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

  protected edit(line: ConfigLine): void {
    this.draft = line.text;
    this.editing.set(line.text);
  }

  protected async save(): Promise<void> {
    try {
      const needsRestart = await this.admin.setConfig(this.draft.trim());
      this.restart.update((value) => value || needsRestart);
      this.toasts.success('Configuration saved');
      this.editing.set('');
      await this.load();
    } catch (error) {
      this.toasts.error(error);
    }
  }

  protected async restore(entry: ConfigHistoryEntry): Promise<void> {
    if (!confirm('Restore the configuration with this change? It is saved at once and used after the next restart of the server.')) {
      return;
    }
    try {
      await this.admin.restoreConfig(entry.restoreId);
      // A restored configuration is saved, and the server uses it from its next start.
      this.restart.set(true);
      this.toasts.success('Configuration restored. Restart the server to apply it.');
      await this.load();
    } catch (error) {
      this.toasts.error(error);
    }
  }
}
