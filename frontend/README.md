# s3.lite console

The web console of the server: a browser for buckets and objects (the S3 API) and the administration pages (the admin REST
API under `/api/v1`). It is an Angular application. The server serves its files itself, so there is nothing else to run and
no CORS to set up.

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

## How it talks to the server

Every call is signed in the browser with AWS Signature Version 4 (WebCrypto), with the region `us-east-1` and the service
`s3`, the same as `curl --aws-sigv4` does for `/api/v1`. The access key and the secret key are kept in the session storage
of the tab only. Downloads and shared links are presigned URLs, so the browser streams the file itself.

## Layout

```
src/app/core     signature, signed HTTP client, S3 and admin services, session, helpers
src/app/pages    login, shell with the menu, buckets, objects, administration pages
```

## Tests

```bash
npm test               # Vitest, once
```

The signature is checked against the examples of the AWS documentation.
