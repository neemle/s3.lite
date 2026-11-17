export type IdpFieldType = 'text' | 'password' | 'toggle';

/** Metadata of one key of an identity-provider configuration (drives forms and value lists). */
export interface IdpField {
  readonly key: string;
  readonly label: string;
  readonly tooltip: string;
  readonly placeholder: string;
  readonly type: IdpFieldType;
  readonly required: boolean;
  /** Write-only keys (secrets): entered in forms, never listed in the value view. */
  readonly editOnly: boolean;
}

export type IdpValues = Readonly<Record<string, string>>;

function field(
  key: string,
  label: string,
  more: Partial<IdpField> = {},
): IdpField {
  return {
    key,
    label,
    tooltip: '',
    placeholder: '',
    type: 'text',
    required: false,
    editOnly: false,
    ...more,
  };
}

export const OPENID_FIELDS: readonly IdpField[] = [
  field('config_url', 'Config URL', {
    required: true,
    tooltip: 'Config URL for identity provider configuration',
    placeholder:
      'https://identity-provider-url/.well-known/openid-configuration',
  }),
  field('client_id', 'Client ID', {
    required: true,
    tooltip: 'Identity provider Client ID',
    placeholder: 'Enter Client ID',
  }),
  field('client_secret', 'Client Secret', {
    required: true,
    tooltip: 'Identity provider Client Secret',
    placeholder: 'Enter Client Secret',
    type: 'password',
    editOnly: true,
  }),
  field('claim_name', 'Claim Name', {
    tooltip: 'Claim from which the server will read the policy or role to use',
    placeholder: 'Enter Claim Name',
  }),
  field('display_name', 'Display Name', { placeholder: 'Enter Display Name' }),
  field('claim_prefix', 'Claim Prefix', { placeholder: 'Enter Claim Prefix' }),
  field('scopes', 'Scopes', { placeholder: 'openid,profile,email' }),
  field('redirect_uri', 'Redirect URI', {
    placeholder: 'https://console-endpoint-url/oauth_callback',
  }),
  field('role_policy', 'Role Policy', { placeholder: 'readonly' }),
  field('claim_userinfo', 'Claim User Info', { type: 'toggle' }),
  field('redirect_uri_dynamic', 'Redirect URI Dynamic', { type: 'toggle' }),
];

export const LDAP_FIELDS: readonly IdpField[] = [
  field('server_insecure', 'Server Insecure', {
    type: 'toggle',
    tooltip: 'Disable SSL certificate verification',
  }),
  field('server_addr', 'Server Address', {
    required: true,
    tooltip: 'AD/LDAP server address e.g. "myldapserver.com:636"',
    placeholder: 'myldapserver.com:636',
  }),
  field('lookup_bind_dn', 'Lookup Bind DN', {
    required: true,
    tooltip:
      'DN (Distinguished Name) of the LDAP read-only service account used for DN and group lookups',
    placeholder: 'cn=admin,dc=min,dc=io',
  }),
  field('lookup_bind_password', 'Lookup Bind Password', {
    required: true,
    tooltip:
      'Password of the LDAP read-only service account used for DN and group lookups',
    placeholder: 'admin',
    type: 'password',
    editOnly: true,
  }),
  field('user_dn_search_base_dn', 'User DN Search Base', {
    required: true,
    placeholder: 'DC=example,DC=net',
  }),
  field('user_dn_search_filter', 'User DN Search Filter', {
    required: true,
    placeholder: '(sAMAccountName=%s)',
  }),
  field('group_search_base_dn', 'Group Search Base DN', {
    placeholder: 'ou=swengg,dc=min,dc=io',
  }),
  field('group_search_filter', 'Group Search Filter', {
    placeholder: '(&(objectclass=groupofnames)(member=%d))',
  }),
];

/** LDAP keys whose presence means "an LDAP server is configured". */
export const LDAP_CORE_KEYS: readonly string[] = [
  'server_addr',
  'lookup_bind_dn',
  'user_dn_search_base_dn',
  'user_dn_search_filter',
];
