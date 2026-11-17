/** Discrete parts of a database connection, composed into the target's connection string. */
export interface DbConnection {
  readonly host: string;
  readonly port: string;
  readonly database: string;
  readonly user: string;
  readonly password: string;
  /** Postgres only; empty leaves the server default. */
  readonly sslMode: string;
}

export const EMPTY_CONNECTION: DbConnection = {
  host: '',
  port: '',
  database: '',
  user: '',
  password: '',
  sslMode: '',
};

/** `host=h dbname=d user=u password=p port=5432 sslmode=require`, empty parts left out. */
export function postgresConnectionString(c: DbConnection): string {
  const parts: [string, string][] = [
    ['host', c.host],
    ['dbname', c.database],
    ['user', c.user],
    ['password', c.password],
    ['port', c.port],
    ['sslmode', c.sslMode],
  ];
  return parts
    .filter(([, value]) => value !== '')
    .map(([key, value]) => `${key}=${value}`)
    .join(' ');
}

/** `user:password@tcp(host:port)/database`. */
export function mysqlDsn(c: DbConnection): string {
  const parts = [c.host, c.port, c.database, c.user, c.password];
  if (parts.every((part) => part === '')) {
    return '';
  }
  return `${c.user}:${c.password}@tcp(${c.host}:${c.port})/${c.database}`;
}

export function composeConnection(configKey: string, c: DbConnection): string {
  return configKey === 'notify_mysql'
    ? mysqlDsn(c)
    : postgresConnectionString(c);
}
