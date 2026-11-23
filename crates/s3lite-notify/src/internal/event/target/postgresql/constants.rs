
// "%s" replaced with the table name.
pub(crate) const PSQL_TABLE_EXISTS: &str = "SELECT 1 FROM %s;";

pub(crate) const PSQL_CREATE_NAMESPACE_TABLE: &str = "CREATE TABLE %s (key VARCHAR PRIMARY KEY, value JSONB);";

pub(crate) const PSQL_CREATE_ACCESS_TABLE: &str = "CREATE TABLE %s (event_time TIMESTAMP WITH TIME ZONE NOT NULL, event_data JSONB);";

pub(crate) const PSQL_UPDATE_ROW: &str = "INSERT INTO %s (key, value) VALUES ($1, $2) ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value;";

pub(crate) const PSQL_DELETE_ROW: &str = "DELETE FROM %s WHERE key = $1;";

pub(crate) const PSQL_INSERT_ROW: &str = "INSERT INTO %s (event_time, event_data) VALUES ($1, $2);";

// Postgres constants
pub(crate) const POSTGRES_FORMAT: &str = "format";

pub(crate) const POSTGRES_CONNECTION_STRING: &str = "connection_string";

pub(crate) const POSTGRES_TABLE: &str = "table";

pub(crate) const POSTGRES_QUEUE_DIR: &str = "queue_dir";

pub(crate) const POSTGRES_QUEUE_LIMIT: &str = "queue_limit";

pub(crate) const POSTGRES_MAX_OPEN_CONNECTIONS: &str = "max_open_connections";

pub(crate) const ENV_POSTGRES_ENABLE: &str = "S3LITE_NOTIFY_POSTGRES_ENABLE";

pub(crate) const ENV_POSTGRES_FORMAT: &str = "S3LITE_NOTIFY_POSTGRES_FORMAT";

pub(crate) const ENV_POSTGRES_CONNECTION_STRING: &str = "S3LITE_NOTIFY_POSTGRES_CONNECTION_STRING";

pub(crate) const ENV_POSTGRES_TABLE: &str = "S3LITE_NOTIFY_POSTGRES_TABLE";

pub(crate) const ENV_POSTGRES_QUEUE_DIR: &str = "S3LITE_NOTIFY_POSTGRES_QUEUE_DIR";

pub(crate) const ENV_POSTGRES_QUEUE_LIMIT: &str = "S3LITE_NOTIFY_POSTGRES_QUEUE_LIMIT";

pub(crate) const ENV_POSTGRES_MAX_OPEN_CONNECTIONS: &str = "S3LITE_NOTIFY_POSTGRES_MAX_OPEN_CONNECTIONS";
