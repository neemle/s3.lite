#!/usr/bin/env bash
# Copy the files the server copy of this tree (S3LITE_REMOTE_NAME) changed or added back into the local tree.
set -euo pipefail
cd "$(dirname "$0")/../.."
R="${S3LITE_REMOTE:-rnr5090}"; N="${S3LITE_REMOTE_NAME:?set S3LITE_REMOTE_NAME}"; D="/dev/shm/s3lite/$N/src"
ssh "$R" "cd $D && git -c core.quotepath=off ls-files -m -o --exclude-standard -z | tar --null -T - -cf -" | tar -xf -
