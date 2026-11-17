import {
  ChangeDetectionStrategy,
  Component,
  OnInit,
  computed,
  inject,
  signal,
} from '@angular/core';
import { MatButton } from '@angular/material/button';
import {
  MatButtonToggle,
  MatButtonToggleGroup,
} from '@angular/material/button-toggle';
import {
  MatFormField,
  MatLabel,
  MatPrefix,
} from '@angular/material/form-field';
import { MatIcon } from '@angular/material/icon';
import { MatInput } from '@angular/material/input';
import { RouterLink, RouterOutlet } from '@angular/router';
import { Bucket } from '../../../api/models/bucket';
import { PermissionService } from '../../../core/permissions/permission.service';
import { formatBytes } from '../../../shared/bucket-format';
import { BucketListStore } from '../../../shared/bucket-list-store';
import { ErrorBanner } from '../../../shared/error-banner/error-banner';
import { LoadingState } from '../../../shared/loading-state/loading-state';
import { PageHeader } from '../../../shared/page-header/page-header';
import {
  CREATE_BUCKET_SCOPES,
  LIST_BUCKET_SCOPES,
} from '../browser-permissions';
import { BrowseView, accessLabel, filterBrowsable } from './browse-rows';

/** Landing page: the buckets the user may browse, as cards or a list, each linking to its objects. */
@Component({
  selector: 'app-bucket-browser-list',
  imports: [
    ErrorBanner,
    LoadingState,
    MatButton,
    MatButtonToggle,
    MatButtonToggleGroup,
    MatFormField,
    MatIcon,
    MatInput,
    MatLabel,
    MatPrefix,
    PageHeader,
    RouterLink,
    RouterOutlet,
  ],
  templateUrl: './bucket-browser-list.html',
  styleUrl: './bucket-browser-list.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class BucketBrowserList implements OnInit {
  protected readonly store = inject(BucketListStore);
  private readonly permissions = inject(PermissionService);

  protected readonly term = signal('');
  protected readonly view = signal<BrowseView>('cards');

  protected readonly canCreate = computed(() =>
    this.permissions.has('*', CREATE_BUCKET_SCOPES),
  );
  protected readonly canList = computed(() =>
    this.permissions.has('*', LIST_BUCKET_SCOPES),
  );
  protected readonly matches = computed(() =>
    filterBrowsable(this.store.buckets(), this.term()),
  );

  ngOnInit(): void {
    void this.store.load();
  }

  protected search(event: Event): void {
    this.term.set((event.target as HTMLInputElement).value);
  }

  protected access(bucket: Bucket): string {
    return accessLabel(bucket);
  }

  protected size(bucket: Bucket): string {
    return formatBytes(bucket.size);
  }
}
