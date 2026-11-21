// This file is part of MinIO Console Server
// Copyright (c) 2023 MinIO, Inc.
//
// This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later version.
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the implied warranty
// of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU Affero General Public License for more details.
// You should have received a copy of the GNU Affero General Public License along with this program. If not, see
// <http://www.gnu.org/licenses/>.
//
// Modified (AGPL-3.0 section 5(a)): ported from React to Angular and adapted to the s3.lite server by the s3.lite authors,
// last changed 2026-11-21.
// SPDX-License-Identifier: AGPL-3.0-or-later
import {
  ChangeDetectionStrategy,
  Component,
  DestroyRef,
  computed,
  effect,
  inject,
  input,
  signal,
  untracked,
} from '@angular/core';
import { takeUntilDestroyed } from '@angular/core/rxjs-interop';
import { MatDialog } from '@angular/material/dialog';
import { ActivatedRoute, Params, Router, RouterOutlet } from '@angular/router';
import { debounceTime, filter } from 'rxjs';
import { NotificationService } from '../../../core/layout/notification.service';
import { PermissionService } from '../../../core/permissions/permission.service';
import { ErrorBanner } from '../../../shared/error-banner/error-banner';
import { LoadingState } from '../../../shared/loading-state/loading-state';
import { PageHeader } from '../../../shared/page-header/page-header';
import {
  CreateFolderData,
  CreateFolderDialog,
} from '../create-folder-dialog/create-folder-dialog';
import {
  DeleteObjectsData,
  DeleteObjectsDialog,
} from '../delete-objects-dialog/delete-objects-dialog';
import { FileDropZone } from '../file-drop-zone/file-drop-zone';
import { ObjectBreadcrumb } from '../object-breadcrumb/object-breadcrumb';
import { ObjectTable } from '../object-table/object-table';
import { ObjectToolbar } from '../object-toolbar/object-toolbar';
import { TransferPanel } from '../transfer-panel/transfer-panel';
import { DeleteOptions, ObjectActions } from '../data/object-actions';
import { ObjectBrowserStore } from '../data/object-browser-store';
import { SortState, filterRows, sortRows } from '../data/object-list';
import { normalizePrefix, permissionResource } from '../data/object-path';
import { ObjectRow } from '../data/object-row';
import { OBJECT_SCOPES } from '../data/object-scopes';
import { TransferStore, UploadItem } from '../data/transfer-store';

const REFRESH_DEBOUNCE_MS = 400;

/**
 * The object browser of one bucket. Navigation state lives in the URL (query parameters
 * `prefix`, `versions`, and `key`, `versionId` for the details child route); the listing comes from
 * the route-scoped store, filters/sort/selection are local UI state.
 */
@Component({
  selector: 'app-object-browser-page',
  imports: [
    RouterOutlet,
    PageHeader,
    ErrorBanner,
    LoadingState,
    FileDropZone,
    ObjectBreadcrumb,
    ObjectTable,
    ObjectToolbar,
    TransferPanel,
  ],
  providers: [ObjectBrowserStore],
  templateUrl: './object-browser-page.html',
  styleUrl: './object-browser-page.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class ObjectBrowserPage {
  /** Route parameter `:bucket` of the mounting route. */
  readonly bucket = input.required<string>();
  /** Query parameters. */
  readonly prefix = input<string | undefined>();
  readonly key = input<string | undefined>();
  readonly versions = input<string | undefined>();

  protected readonly store = inject(ObjectBrowserStore);
  private readonly transfers = inject(TransferStore);
  private readonly actions = inject(ObjectActions);
  private readonly permissions = inject(PermissionService);
  private readonly notifications = inject(NotificationService);
  private readonly dialog = inject(MatDialog);
  private readonly router = inject(Router);
  private readonly route = inject(ActivatedRoute);

  protected readonly search = signal('');
  protected readonly showDeleted = signal(false);
  protected readonly sort = signal<SortState>({
    field: 'name',
    direction: 'asc',
  });
  protected readonly selected = signal<ReadonlySet<string>>(new Set());
  protected readonly detailsOpen = signal(false);

  protected readonly currentPrefix = computed(() =>
    normalizePrefix(this.prefix()),
  );
  protected readonly versionsMode = computed(() =>
    ['1', 'true'].includes(this.versions() ?? ''),
  );
  protected readonly visibleRows = computed(() => {
    const filtered = filterRows(this.store.rows(), {
      search: this.search(),
      showDeleted: this.showDeleted(),
    });
    return sortRows(filtered, this.sort());
  });
  protected readonly selectedRows = computed(() =>
    this.store.rows().filter((row) => this.selected().has(row.id)),
  );

  private readonly resource = computed(() =>
    permissionResource(this.bucket(), this.currentPrefix()),
  );
  protected readonly canList = computed(() =>
    this.permissions.has(this.bucket(), OBJECT_SCOPES.list),
  );
  protected readonly canUpload = computed(() =>
    this.permissions.has(this.resource(), OBJECT_SCOPES.upload),
  );
  protected readonly canDownload = computed(() =>
    this.permissions.has(this.resource(), OBJECT_SCOPES.download),
  );
  protected readonly canDelete = computed(() =>
    this.permissions.has(this.resource(), OBJECT_SCOPES.remove),
  );
  protected readonly emptyMessage = computed(() =>
    this.canList()
      ? 'This location is empty, upload a file or drop it here.'
      : 'You are not allowed to list this bucket.',
  );

  constructor() {
    effect(() => {
      const query = {
        bucket: this.bucket(),
        prefix: this.currentPrefix(),
        versions: this.versionsMode(),
      };
      untracked(() => {
        this.selected.set(new Set());
        this.store.open(query);
      });
    });
    this.transfers.settled$
      .pipe(
        filter((kind) => kind === 'upload'),
        debounceTime(REFRESH_DEBOUNCE_MS),
        takeUntilDestroyed(inject(DestroyRef)),
      )
      .subscribe(() => this.store.refresh());
  }

  protected openRow(row: ObjectRow): void {
    if (row.folder) {
      void this.navigate([], { prefix: row.key, key: null, versionId: null });
      return;
    }
    void this.navigate(['details'], {
      key: row.key,
      versionId: row.versionId || null,
    });
  }

  protected setVersions(on: boolean): void {
    void this.navigate([], {
      versions: on ? '1' : null,
      key: null,
      versionId: null,
    });
  }

  protected upload(items: readonly UploadItem[]): void {
    if (this.canUpload()) {
      this.transfers.uploadFiles(this.bucket(), this.currentPrefix(), items);
    }
  }

  protected download(): void {
    const rows = this.selectedRows().filter((row) => !row.deleted);
    const [first] = rows;
    if (rows.length === 1 && first) {
      this.transfers.downloadRow(this.bucket(), first);
    } else if (rows.length > 1) {
      this.transfers.downloadZip(
        this.bucket(),
        rows.map((row) => row.key),
      );
    }
  }

  protected createFolder(): void {
    const data: CreateFolderData = {
      location: `${this.bucket()}/${this.currentPrefix()}`,
      existingKeys: this.store.rows().map((row) => row.key),
      prefix: this.currentPrefix(),
    };
    this.dialog
      .open<CreateFolderDialog, CreateFolderData, string>(CreateFolderDialog, {
        data,
        width: '420px',
      })
      .afterClosed()
      .pipe(filter((name): name is string => !!name))
      .subscribe((name) => {
        void this.navigate([], {
          prefix: `${this.currentPrefix()}${name}/`,
          key: null,
        });
      });
  }

  protected deleteSelected(): void {
    const rows = this.selectedRows();
    const data: DeleteObjectsData = {
      count: rows.length,
      versioned: this.store.versioned(),
      versionsMode: this.versionsMode(),
      canBypass: this.permissions.has(
        this.bucket(),
        OBJECT_SCOPES.bypassGovernance,
      ),
      run: (options: DeleteOptions) =>
        this.actions.deleteRows(this.bucket(), rows, options),
    };
    this.dialog
      .open<DeleteObjectsDialog, DeleteObjectsData, boolean>(
        DeleteObjectsDialog,
        { data, width: '460px' },
      )
      .afterClosed()
      .pipe(filter((deleted) => deleted === true))
      .subscribe(() => this.afterDelete());
  }

  private afterDelete(): void {
    this.notifications.info('Objects deleted successfully.');
    this.selected.set(new Set());
    this.store.refresh();
  }

  private navigate(commands: string[], queryParams: Params): Promise<boolean> {
    return this.router.navigate(commands, {
      relativeTo: this.route,
      queryParams,
      queryParamsHandling: 'merge',
    });
  }
}
