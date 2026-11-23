use s3lite_types::reloc::iam::IAMUserType;

// What a watched IAM config key holds, by the prefix of its path.
pub(super) enum WatchedRecord {
    User(IAMUserType),
    Group,
    Policy,
    PolicyMapping { user_type: IAMUserType, is_group: bool },
}
