export interface IdpHelp {
  readonly title: string;
  readonly paragraphs: readonly string[];
  readonly docLink: string;
}

const DOCS =
  'https://min.io/docs/minio/linux/operations/external-iam.html?ref=con';

export const OPENID_HELP: IdpHelp = {
  title: 'Learn more about OpenID configurations',
  paragraphs: [
    'The server supports an OpenID Connect (OIDC) compatible identity ' +
      'provider such as Okta, KeyCloak, Dex, Google or Facebook for ' +
      'external management of user identities.',
    'Configuring an external identity provider enables single sign-on ' +
      'workflows, where applications authenticate against the provider ' +
      'before accessing the server.',
  ],
  docLink: `${DOCS}#s3.lite-external-iam-oidc`,
};

export const LDAP_HELP: IdpHelp = {
  title: 'Learn more about LDAP configurations',
  paragraphs: [
    'The server supports an Active Directory or LDAP (AD/LDAP) service ' +
      'for external management of user identities. An external identity ' +
      'provider enables single sign-on workflows.',
    'The server queries the configured AD/LDAP service to verify the ' +
      'credentials supplied by the application and optionally returns the ' +
      'groups the user belongs to. Two modes exist: Lookup-Bind and ' +
      'Username-Bind.',
    'Lookup-Bind is the preferred mode. Username-Bind is a legacy mode ' +
      'retained for backwards compatibility only.',
  ],
  docLink: `${DOCS}#s3.lite-external-iam-ad-ldap`,
};
