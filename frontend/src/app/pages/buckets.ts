import { ChangeDetectionStrategy, Component, OnInit, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { RouterLink } from '@angular/router';
import { formatDate } from '../core/format';
import { BucketInfo, S3Service } from '../core/s3.service';
import { ToastService } from '../core/toast.service';

@Component({
  selector: 'app-buckets',
  imports: [FormsModule, RouterLink],
  changeDetection: ChangeDetectionStrategy.OnPush,
  template: `
    <div class="page">
      <div class="page-head">
        <div class="grow"><h1>Buckets</h1><p class="muted">The buckets you can see.</p></div>
        <form class="row" (ngSubmit)="create()">
          <input name="name" [(ngModel)]="name" placeholder="new-bucket" aria-label="New bucket name" autocomplete="off" />
          <button class="btn primary" type="submit" [disabled]="!name.trim() || busy()">Create bucket</button>
        </form>
      </div>
      @if (loading()) {
        <p class="muted"><span class="spinner"></span> Loading…</p>
      } @else if (buckets().length === 0) {
        <div class="card empty">No buckets yet.</div>
      } @else {
        <table>
          <thead><tr><th>Name</th><th>Created</th><th></th></tr></thead>
          <tbody>
            @for (bucket of buckets(); track bucket.name) {
              <tr>
                <td><a [routerLink]="['/objects', bucket.name]">{{ bucket.name }}</a></td>
                <td class="muted">{{ date(bucket.created) }}</td>
                <td class="actions"><button class="btn small danger" type="button" (click)="remove(bucket)">Delete</button></td>
              </tr>
            }
          </tbody>
        </table>
      }
    </div>
  `,
})
export class Buckets implements OnInit {
  private readonly s3 = inject(S3Service);
  private readonly toasts = inject(ToastService);

  protected readonly buckets = signal<BucketInfo[]>([]);
  protected readonly loading = signal(true);
  protected readonly busy = signal(false);
  protected name = '';
  protected readonly date = formatDate;

  ngOnInit(): void {
    void this.load();
  }

  protected async load(): Promise<void> {
    this.loading.set(true);
    try {
      this.buckets.set((await this.s3.listBuckets()).sort((a, b) => a.name.localeCompare(b.name)));
    } catch (error) {
      this.toasts.error(error);
    } finally {
      this.loading.set(false);
    }
  }

  protected async create(): Promise<void> {
    const name = this.name.trim();
    this.busy.set(true);
    try {
      await this.s3.createBucket(name);
      this.name = '';
      this.toasts.success(`Bucket ${name} created`);
      await this.load();
    } catch (error) {
      this.toasts.error(error);
    } finally {
      this.busy.set(false);
    }
  }

  protected async remove(bucket: BucketInfo): Promise<void> {
    if (!confirm(`Delete the bucket ${bucket.name}? It must be empty.`)) {
      return;
    }
    try {
      await this.s3.deleteBucket(bucket.name);
      this.toasts.success(`Bucket ${bucket.name} deleted`);
      await this.load();
    } catch (error) {
      this.toasts.error(error);
    }
  }
}
