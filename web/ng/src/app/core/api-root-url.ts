/** API base path, resolved against <base href> so sub-path deployments keep working. */
export function apiRootUrl(baseUri: string = document.baseURI): string {
  return new URL('api/v1', baseUri).pathname;
}
