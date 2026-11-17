import { Injectable, computed, inject, signal } from '@angular/core';
import { Bucket } from '../api/models/bucket';
import { MakeBucketRequest } from '../api/models/make-bucket-request';
import { BucketService } from '../api/services/bucket.service';
import { toApiFailure } from '../core/http/api-failure';

/** Server state of the bucket list (GET /buckets and its mutations). */
@Injectable({ providedIn: 'root' })
export class BucketListStore {
  private readonly api = inject(BucketService);
  private readonly bucketsState = signal<readonly Bucket[]>([]);
  private readonly loadingState = signal(false);
  private readonly errorState = signal<string | null>(null);

  readonly buckets = this.bucketsState.asReadonly();
  readonly loading = this.loadingState.asReadonly();
  readonly error = this.errorState.asReadonly();
  readonly names = computed(() => this.bucketsState().map((b) => b.name));

  async load(): Promise<void> {
    this.loadingState.set(true);
    this.errorState.set(null);
    try {
      const response = await this.api.listBuckets();
      this.bucketsState.set(response.buckets ?? []);
    } catch (error) {
      this.errorState.set(toApiFailure(error).message);
    } finally {
      this.loadingState.set(false);
    }
  }

  /** Creates the bucket and refreshes the list; rejects with the ApiFailure. */
  async create(body: MakeBucketRequest): Promise<void> {
    await this.api.makeBucket({ body });
    await this.load();
  }

  /** Deletes the bucket and drops it from the list; rejects with the ApiFailure. */
  async remove(name: string): Promise<void> {
    await this.api.deleteBucket({ name });
    this.bucketsState.update((list) => list.filter((b) => b.name !== name));
  }
}
