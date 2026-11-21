// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { Injectable, inject } from '@angular/core';
import { AdminApi } from './admin-api';
import { GrantsBuilder } from './grants-builder';
import { CredentialStore } from './signing/credential-store';
import { ObjectDeleter } from './objects/object-deleter';
import { ObjectDetailsReader } from './objects/object-details-reader';
import { ObjectLister } from './objects/object-lister';
import { ZipDownloader } from './objects/zip-downloader';
import { S3Api } from './signing/s3-api';
import { S3ObjectApi } from './signing/s3-object-api';

/** Everything a handler needs to talk to the server: one context object instead of a long list of arguments. */
@Injectable({ providedIn: 'root' })
export class ServerClient {
  readonly admin = inject(AdminApi);
  readonly s3 = inject(S3Api);
  readonly objects = inject(S3ObjectApi);
  readonly lister = inject(ObjectLister);
  readonly deleter = inject(ObjectDeleter);
  readonly details = inject(ObjectDetailsReader);
  readonly zip = inject(ZipDownloader);
  readonly credentials = inject(CredentialStore);
  readonly grants = inject(GrantsBuilder);
}
