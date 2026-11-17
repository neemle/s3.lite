import { BucketObject } from '../../api/models/bucket-object';
import { GetBucketRetentionConfigBody } from '../../api/models/get-bucket-retention-config-body';

/** Which object (and optionally which version) the panel shows; read from the route. */
export interface ObjectRef {
  readonly bucket: string;
  readonly key: string;
  readonly versionId: string;
}

/** Bucket facts that decide which object actions are offered. */
export interface BucketContext {
  readonly versioned: boolean;
  readonly lockingEnabled: boolean;
  readonly retention: GetBucketRetentionConfigBody | null;
}

export type PreviewKind = 'image' | 'pdf' | 'audio' | 'video' | 'text' | 'none';

export type ObjectMetadata = Readonly<Record<string, unknown>>;

export type LoadStatus = 'idle' | 'loading' | 'ready' | 'error';

/** Everything a dialog needs to act on one version of an object. */
export interface ObjectTarget {
  readonly bucket: string;
  readonly object: BucketObject;
}

export const EMPTY_REF: ObjectRef = { bucket: '', key: '', versionId: '' };

export const EMPTY_CONTEXT: BucketContext = {
  versioned: false,
  lockingEnabled: false,
  retention: null,
};
