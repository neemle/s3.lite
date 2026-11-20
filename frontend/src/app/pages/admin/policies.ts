import { ChangeDetectionStrategy, Component, OnInit, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { AdminService } from '../../core/admin.service';
import { ToastService } from '../../core/toast.service';

const TEMPLATE = JSON.stringify({ Version: '2012-10-17', Statement: [{ Effect: 'Allow', Action: ['s3:GetObject'], Resource: ['arn:aws:s3:::*'] }] }, null, 2);

@Component({
  selector: 'app-policies',
  imports: [FormsModule],
  changeDetection: ChangeDetectionStrategy.OnPush,
  template: `
    <div class="page">
      <div class="page-head"><div class="grow"><h1>Policies</h1><p class="muted">IAM policy documents that users and groups can have.</p></div></div>

      <div class="card">
        <h2>{{ editing() ? 'Edit ' + name : 'New policy' }}</h2>
        <form (ngSubmit)="save()">
          <label class="field"><span>Name</span><input name="name" [(ngModel)]="name" [readOnly]="editing()" autocomplete="off" /></label>
          <label class="field"><span>Document (JSON)</span><textarea name="document" [(ngModel)]="document" spellcheck="false" rows="12"></textarea></label>
          @if (problem()) { <p class="bad" role="alert">{{ problem() }}</p> }
          <div class="row">
            <button class="btn primary" type="submit" [disabled]="!name.trim()">Save policy</button>
            @if (editing()) { <button class="btn" type="button" (click)="reset()">Cancel</button> }
          </div>
        </form>
      </div>

      @if (loading()) {
        <p class="muted"><span class="spinner"></span> Loading…</p>
      } @else {
        <table>
          <thead><tr><th>Policy</th><th>Statements</th><th></th></tr></thead>
          <tbody>
            @for (entry of entries(); track entry.name) {
              <tr>
                <td class="mono">{{ entry.name }}</td>
                <td class="muted">{{ entry.statements }}</td>
                <td class="actions">
                  <button class="btn small" type="button" (click)="edit(entry.name)">Edit</button>
                  <button class="btn small danger" type="button" (click)="remove(entry.name)">Delete</button>
                </td>
              </tr>
            }
          </tbody>
        </table>
      }
    </div>
  `,
})
export class Policies implements OnInit {
  private readonly admin = inject(AdminService);
  private readonly toasts = inject(ToastService);

  protected readonly entries = signal<{ name: string; statements: number }[]>([]);
  protected readonly loading = signal(true);
  protected readonly editing = signal(false);
  protected readonly problem = signal('');
  protected name = '';
  protected document = TEMPLATE;
  private documents: Record<string, unknown> = {};

  ngOnInit(): void {
    void this.load();
  }

  protected async load(): Promise<void> {
    this.loading.set(true);
    try {
      this.documents = (await this.admin.policies()) ?? {};
      this.entries.set(
        Object.keys(this.documents)
          .sort()
          .map((name) => ({ name, statements: ((this.documents[name] as { Statement?: unknown[] })?.Statement ?? []).length })),
      );
    } catch (error) {
      this.toasts.error(error);
    } finally {
      this.loading.set(false);
    }
  }

  protected edit(name: string): void {
    this.name = name;
    this.document = JSON.stringify(this.documents[name], null, 2);
    this.problem.set('');
    this.editing.set(true);
  }

  protected reset(): void {
    this.name = '';
    this.document = TEMPLATE;
    this.problem.set('');
    this.editing.set(false);
  }

  protected async save(): Promise<void> {
    let parsed: unknown;
    try {
      parsed = JSON.parse(this.document);
    } catch (error) {
      this.problem.set(`The document is not JSON: ${error instanceof Error ? error.message : error}`);
      return;
    }
    this.problem.set('');
    try {
      await this.admin.putPolicy(this.name.trim(), parsed);
      this.toasts.success(`Policy ${this.name.trim()} saved`);
      this.reset();
      await this.load();
    } catch (error) {
      this.problem.set(error instanceof Error ? error.message : String(error));
    }
  }

  protected async remove(name: string): Promise<void> {
    if (!confirm(`Delete the policy ${name}?`)) {
      return;
    }
    try {
      await this.admin.removePolicy(name);
      this.toasts.success(`Policy ${name} deleted`);
      await this.load();
    } catch (error) {
      this.toasts.error(error);
    }
  }
}
