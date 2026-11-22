// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { Injectable, inject } from '@angular/core';
import { AdminApi } from './admin-api';
import { ConfigApi } from './config/config-api';
import { BucketSubscriptions } from './events/bucket-subscriptions';
import { NotificationTargets } from './events/notification-targets';
import { ReplicationRules } from './replication/replication-rules';
import { ReplicationSetup } from './replication/replication-setup';
import { GrantsBuilder } from './grants-builder';
import { EffectivePolicy } from './identity/effective-policy';
import { GroupMemberships } from './identity/group-memberships';
import { IdentityApi } from './identity/identity-api';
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
  readonly config = inject(ConfigApi);
  readonly notifications = inject(NotificationTargets);
  readonly subscriptions = inject(BucketSubscriptions);
  readonly replication = inject(ReplicationRules);
  readonly replicationSetup = inject(ReplicationSetup);
  readonly identity = inject(IdentityApi);
  readonly memberships = inject(GroupMemberships);
  readonly effectivePolicy = inject(EffectivePolicy);
  readonly s3 = inject(S3Api);
  readonly objects = inject(S3ObjectApi);
  readonly lister = inject(ObjectLister);
  readonly deleter = inject(ObjectDeleter);
  readonly details = inject(ObjectDetailsReader);
  readonly zip = inject(ZipDownloader);
  readonly credentials = inject(CredentialStore);
  readonly grants = inject(GrantsBuilder);
}
