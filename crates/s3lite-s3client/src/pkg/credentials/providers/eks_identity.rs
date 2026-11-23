
// ---------------------------------------------------------------------------------------------
// IAM (EC2 / ECS / EKS web identity)

#[derive(Debug, Clone, Default)]
pub struct EKSIdentity {
    pub token_file: String,
    pub role_arn: String,
    pub role_session_name: String,
}
