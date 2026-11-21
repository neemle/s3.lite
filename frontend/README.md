# s3.lite console

The web console of the server. It has two areas, each with a frame of its own:

- **Files** (`/_console/files`) is where a person works with their files: buckets as cards, a file manager (upload by drop,
  folders, rename, share links, details with a preview, versions and deleted files), and the settings of a bucket (versions,
  automatic rules such as "delete after 30 days", and who can open the files).
- **Administration** (`/_console/admin`) is where an administrator runs the storage: an overview with charts, buckets and
  their limits, drives and pools, remote tiers, users, groups, permission sets (a simple builder and an advanced text tab),
  access keys, settings in plain language, and health with a check that repairs.

The area follows what the server lets the signed-in user do: a user who is not an administrator has the files area only.
The language (English, Ukrainian) and the theme (automatic, light, dark) follow the system and can be changed in the top bar.

It is an Angular application. The server serves its files itself, so there is nothing else to run and no CORS to set up.

## Build and run

```bash
cd frontend
npm install            # Node 20.19+, 22.12+ or 24+
npm run build          # writes the files to frontend/dist
```

Start the server from the root of the repository: it looks for `frontend/dist` (a directory with an `index.html`) and serves
it under `/_console/`.

```bash
s3lite server /data                      # console at http://localhost:9000/_console/
s3lite server /data --console-dir /srv/console   # or from another directory (S3LITE_CONSOLE_DIR)
```

While you work on the console, `npm run watch` rebuilds `frontend/dist` on every change; reload the page.
`scripts/console_dev.sh` starts a server in Docker with a local `frontend/dist` for a look at the console.

## How it talks to the server

Every call is signed in the browser with AWS Signature Version 4 (WebCrypto), with the region `us-east-1` and the service
`s3`, the same as `curl --aws-sigv4` does for `/api/v1`. The access key and the secret key are kept in the session storage
of the tab only. Downloads and shared links are presigned URLs, so the browser streams the file itself.

## Design

- `src/styles/tokens.css` holds the design tokens (colours for both themes, type, spacing, radii); `base.css` and
  `components.css` build the components on them. A component never uses a literal colour.
- Every text goes through the i18n service (`src/app/core/i18n.ts`). The English texts are the source; the Ukrainian ones
  must have every key (the compiler and a test check it). `scripts/i18n_add.py` appends texts to the admin dictionaries.
- Forms say what a setting does and use the control that fits it. The settings form is made from what the server says about
  the keys of each subsystem (`/api/v1/config/help`), so a new key of the server appears without a change here.
- A change that cannot be undone asks first, and a big one asks to type the name.

## Layout

```
src/app/core     signature, signed HTTP client, S3 and admin services, session, i18n, theme, dialogs
src/app/shell    the frames of the two areas, the brand, the user menu
src/app/shared   icons, modal, dropdown, charts (ring, bars, columns, drive map), picker lists
src/app/files    the files area: buckets, file manager, upload queue, dialogs, rules, access, versions
src/app/admin    the administration area, one page per file
src/app/i18n     the dictionaries
src/styles       tokens, base, components
```

## Tests

```bash
npm test               # Vitest, once
```

The signature is checked against the examples of the AWS documentation.
