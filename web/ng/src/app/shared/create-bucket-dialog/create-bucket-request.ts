import { MakeBucketRequest } from '../../api/models/make-bucket-request';
import { ObjectRetentionMode } from '../../api/models/object-retention-mode';
import { ObjectRetentionUnit } from '../../api/models/object-retention-unit';
import { SizeUnit, toBytes } from '../bucket-format';

/** Raw value of the create-bucket form. */
export interface CreateBucketForm {
  readonly name: string;
  readonly versioning: boolean;
  readonly locking: boolean;
  readonly quotaEnabled: boolean;
  readonly quotaAmount: number;
  readonly quotaUnit: SizeUnit;
  readonly retentionEnabled: boolean;
  readonly retentionMode: ObjectRetentionMode;
  readonly retentionUnit: ObjectRetentionUnit;
  readonly retentionValidity: number;
}

/** Maps the form to POST /buckets. Object locking implies versioning, retention needs locking. */
export function toMakeBucketRequest(form: CreateBucketForm): MakeBucketRequest {
  const request: MakeBucketRequest = { name: form.name };
  if (form.locking) {
    request.locking = true;
  }
  if (form.versioning || form.locking) {
    request.versioning = { enabled: true };
  }
  if (form.quotaEnabled) {
    request.quota = {
      enabled: true,
      amount: toBytes(form.quotaAmount, form.quotaUnit),
      quota_type: 'hard',
    };
  }
  if (form.locking && form.retentionEnabled) {
    request.retention = {
      mode: form.retentionMode,
      unit: form.retentionUnit,
      validity: form.retentionValidity,
    };
  }
  return request;
}
