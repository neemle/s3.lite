import { ObjectRef, ObjectTarget } from '../object-details.types';

/** The write-API reference for one concrete version of an object. */
export function targetRef(target: ObjectTarget): ObjectRef {
  return {
    bucket: target.bucket,
    key: target.object.name ?? '',
    versionId: target.object.version_id ?? '',
  };
}
