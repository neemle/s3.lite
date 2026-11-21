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
  computed,
  effect,
  inject,
  signal,
} from '@angular/core';
import { MatButton, MatIconButton } from '@angular/material/button';
import { MatIcon } from '@angular/material/icon';
import { ActivatedRoute, Router } from '@angular/router';
import { BucketObject } from '../../../api/models/bucket-object';
import { PermissionService } from '../../../core/permissions/permission.service';
import { ErrorBanner } from '../../../shared/error-banner/error-banner';
import { LoadingState } from '../../../shared/loading-state/loading-state';
import { ObjectDetailsStore } from '../data/object-details.store';
import { ObjectDialogs } from '../data/object-dialogs';
import { ObjectMutations } from '../data/object-mutations';
import { triggerDownload } from '../logic/download';
import { baseName, hasRealVersion } from '../logic/format';
import { ActionId, buildActions } from '../logic/object-actions';
import { objectCapabilities } from '../logic/object-capabilities';
import { previewKind } from '../logic/preview-kind';
import { injectObjectRef } from '../logic/route-object-ref';
import { ObjectActionsMenu } from '../object-actions-menu/object-actions-menu';
import { ObjectMetadataList } from '../object-metadata/object-metadata';
import { ObjectSummary } from '../object-summary/object-summary';
import { VersionEvent } from '../object-version-item/object-version-item';
import { ObjectVersions } from '../object-versions/object-versions';
import { ObjectRef, ObjectTarget } from '../object-details.types';

/**
 * Side panel of one object: facts, system metadata, versions and the object actions.
 * Reads `bucket` from the route chain and `key` / `versionId` from the query string.
 */
@Component({
  selector: 'app-object-details-panel',
  imports: [
    MatButton,
    MatIconButton,
    MatIcon,
    ErrorBanner,
    LoadingState,
    ObjectActionsMenu,
    ObjectMetadataList,
    ObjectSummary,
    ObjectVersions,
  ],
  providers: [ObjectDetailsStore],
  templateUrl: './object-details-panel.html',
  styleUrl: './object-details-panel.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class ObjectDetailsPanel {
  protected readonly store = inject(ObjectDetailsStore);
  private readonly router = inject(Router);
  private readonly route = inject(ActivatedRoute);
  private readonly permissions = inject(PermissionService);
  private readonly dialogs = inject(ObjectDialogs);
  private readonly mutations = inject(ObjectMutations);

  protected readonly ref = injectObjectRef();
  protected readonly versionsOpen = signal(true);
  protected readonly versionSpecific = computed(() => !!this.ref().versionId);
  protected readonly caps = computed(() =>
    objectCapabilities(this.permissions, this.ref().bucket, this.ref().key),
  );
  protected readonly kind = computed(() => {
    const shown = this.store.selected();
    const contentType =
      this.store.metadata()['Content-Type'] ?? shown?.content_type;
    return previewKind(this.ref().key, String(contentType ?? ''));
  });
  protected readonly actions = computed(() => {
    const object = this.store.selected();
    return object
      ? buildActions({
          caps: this.caps(),
          object,
          context: this.store.context(),
          kind: this.kind(),
          versionSpecific: this.versionSpecific(),
          versionsShown: this.versionsOpen(),
        })
      : [];
  });
  protected readonly showVersions = computed(
    () =>
      this.versionsOpen() &&
      this.store.versions().some((v) => hasRealVersion(v.version_id)),
  );

  constructor() {
    effect(() => this.store.apply(this.ref()));
  }

  protected close(): void {
    void this.router.navigate(['..'], {
      relativeTo: this.route.parent ?? this.route,
      queryParams: { key: null, versionId: null },
      queryParamsHandling: 'merge',
    });
  }

  protected selectVersion(versionId: string): void {
    void this.router.navigate([], {
      relativeTo: this.route,
      queryParams: { versionId: versionId || null },
      queryParamsHandling: 'merge',
    });
  }

  protected choose(id: ActionId): void {
    const object = this.store.selected();
    if (object) {
      void this.run(id, { bucket: this.ref().bucket, object });
    }
  }

  protected onVersion(event: VersionEvent): void {
    const target = { bucket: this.ref().bucket, object: event.version };
    if (event.action === 'select') {
      this.selectVersion(
        event.version.is_latest ? '' : (event.version.version_id ?? ''),
      );
    } else {
      void this.runVersion(event.action, target);
    }
  }

  private async run(id: ActionId, target: ObjectTarget): Promise<void> {
    switch (id) {
      case 'download':
        return this.download(target.object);
      case 'preview':
        return this.preview(target);
      case 'share':
        return void (await this.dialogs.share(target));
      case 'tags':
        return this.refreshIf(await this.dialogs.tags(target));
      case 'legalHold':
        return this.refreshIf(await this.dialogs.legalHold(target));
      case 'retention':
        return this.refreshIf(
          await this.dialogs.retention({
            ...target,
            defaults: this.store.context().retention,
          }),
        );
      case 'versions':
        return this.versionsOpen.update((open) => !open);
      case 'delete':
        return this.remove(target, this.versionSpecific());
    }
  }

  private async runVersion(
    action: Exclude<VersionEvent['action'], 'select'>,
    target: ObjectTarget,
  ): Promise<void> {
    switch (action) {
      case 'download':
        return this.download(target.object);
      case 'preview':
        return this.preview(target);
      case 'share':
        return void (await this.dialogs.share(target));
      case 'restore':
        return this.refreshIf(await this.dialogs.restore(target));
      case 'delete':
        return this.remove(target, true);
    }
  }

  private async download(object: BucketObject): Promise<void> {
    const ref: ObjectRef = {
      bucket: this.ref().bucket,
      key: object.name ?? this.ref().key,
      versionId: this.versionRef(object),
    };
    const url = await this.mutations.downloadUrl(ref);
    if (url) {
      triggerDownload(url, baseName(ref.key));
    }
  }

  private preview(target: ObjectTarget): Promise<void> {
    const contentType =
      target.object.content_type ??
      String(this.store.metadata()['Content-Type'] ?? '');
    return this.dialogs.preview({ ...target, contentType });
  }

  private async remove(
    target: ObjectTarget,
    versionSpecific: boolean,
  ): Promise<void> {
    const context = this.store.context();
    const deleted = await this.dialogs.remove({
      ...target,
      versionSpecific,
      versioned: context.versioned,
      canBypass:
        this.caps().bypassGovernance &&
        context.retention?.mode === 'governance',
    });
    if (!deleted) {
      return;
    }
    await this.afterDelete(versionSpecific);
  }

  private async afterDelete(versionSpecific: boolean): Promise<void> {
    if (versionSpecific) {
      this.selectVersion('');
      await this.store.reload();
    }
    if (!versionSpecific || this.store.versions().length === 0) {
      this.close();
    }
  }

  private async refreshIf(changed: boolean): Promise<void> {
    if (changed) {
      await this.store.reload();
    }
  }

  /** Only versioned objects carry a version id into the download URL. */
  private versionRef(object: BucketObject): string {
    return hasRealVersion(object.version_id) ? (object.version_id ?? '') : '';
  }
}
