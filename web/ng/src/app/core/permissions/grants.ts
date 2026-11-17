import { S3_ALL_RESOURCES, SCOPES } from './scopes';

/** Session permissions: resource (ARN or UI key) -> allowed actions. */
export type Grants = Readonly<Record<string, readonly string[]>>;

export interface MatchOptions {
  /** Require every scope instead of any one of them. */
  readonly matchAll?: boolean;
  /** Also accept grants on resources that merely contain the given name. */
  readonly containsResource?: boolean;
}

const S3_PREFIX = 'arn:aws:s3:::';

function wildcardMatches(key: string, path: string): boolean {
  const section = key.split(':').slice(-1)[0] ?? '';
  const pattern = section.replace('/', '\\/').replace('*', '($|\\/?(.*?))');
  try {
    return new RegExp(pattern).test(path);
  } catch {
    return false;
  }
}

function resourceGrants(grants: Grants, name: string): string[] {
  const wildcards = Object.keys(grants).filter(
    (k) => k.includes('*') && k !== S3_ALL_RESOURCES,
  );
  return [
    grants[name],
    grants[`${S3_PREFIX}${name}/*`],
    grants[`${S3_PREFIX}${name}/`],
    grants[`${S3_PREFIX}${name}`],
    ...wildcards.filter((k) => wildcardMatches(k, name)).map((k) => grants[k]),
  ].flatMap((list) => list ?? []);
}

function containedGrants(grants: Grants, name: string): string[] {
  return Object.entries(grants)
    .filter(([key]) => key.includes(`${S3_PREFIX}${name}`))
    .flatMap(([, actions]) => actions);
}

function anyResourceGrants(
  grants: Grants,
  scopes: readonly string[],
): string[] {
  const all = Object.values(grants).flat();
  return scopes.filter((scope) =>
    all.some((a) => a === scope || a === SCOPES.s3All),
  );
}

function satisfies(
  held: readonly string[],
  required: readonly string[],
  matchAll: boolean,
) {
  const s3All = held.includes(SCOPES.s3All);
  const adminAll = held.includes(SCOPES.adminAll);
  const ok = required.filter(
    (scope) =>
      held.includes(scope) ||
      (scope.includes('s3:') && s3All) ||
      (scope.includes('admin:') && adminAll),
  );
  return matchAll ? ok.length === required.length : ok.length > 0;
}

/** Port of the React console's hasPermission(resource, scopes, matchAll, containsResource). */
export function hasPermission(
  grants: Grants,
  resource: string | readonly string[] | undefined,
  scopes: readonly string[],
  options: MatchOptions = {},
): boolean {
  if (!resource || resource.length === 0) {
    return false;
  }
  const names = typeof resource === 'string' ? [resource] : resource;
  const held = [
    ...names.flatMap((name) => resourceGrants(grants, name)),
    ...(options.containsResource
      ? names.flatMap((n) => containedGrants(grants, n))
      : []),
    ...(grants[S3_ALL_RESOURCES] ?? []),
    ...(resource === '*' ? anyResourceGrants(grants, scopes) : []),
  ];
  return satisfies(held, scopes, options.matchAll ?? false);
}
