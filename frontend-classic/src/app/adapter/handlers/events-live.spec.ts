// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { TestBed } from '@angular/core/testing';
import { describe, expect, it } from 'vitest';
import { ConsoleCall, Handler } from '../console-call';
import { CredentialStore } from '../signing/credential-store';
import { ServerClient } from '../server-client';
import { SignedHttp } from '../signing/signed-http';
import { bucketRoutes } from './bucket';
import { systemRoutes } from './system';

/**
 * The events and replication handlers against LIVE throw-away servers: A (with a running webhook target, `notify_webhook:1`)
 * and B, the destination, which A reaches under another name:
 *   S3LITE_LIVE_ENDPOINT=http://localhost:9000 S3LITE_LIVE_ENDPOINT_B=http://localhost:9001 S3LITE_LIVE_TARGET_HOST=consoleevt-b:9000 \
 *   S3LITE_LIVE_USER=admin S3LITE_LIVE_PASSWORD=... npm test
 * Without the endpoints the suite is skipped.
 */
const endpoint = process.env['S3LITE_LIVE_ENDPOINT'];
const endpointB = process.env['S3LITE_LIVE_ENDPOINT_B'];
const targetHost = process.env['S3LITE_LIVE_TARGET_HOST'] ?? '';
const user = process.env['S3LITE_LIVE_USER'] ?? 'admin';
const password = process.env['S3LITE_LIVE_PASSWORD'] ?? '';

function handler(operation: string): Handler {
  return [...bucketRoutes, ...systemRoutes].find((route) => route.operation === operation)!.handler;
}

function call(parts: Partial<ConsoleCall>): ConsoleCall {
  return { params: {}, query: {}, body: null, ...parts };
}

function signIn(server: string): void {
  TestBed.inject(CredentialStore).signIn({ accessKey: user, secretKey: password, endpoint: server, region: 'us-east-1' });
}

function signedIn(server: string): ServerClient {
  TestBed.resetTestingModule();
  sessionStorage.clear();
  signIn(server);
  return TestBed.inject(ServerClient);
}

async function versionedBucket(server: string, name: string): Promise<void> {
  const client = signedIn(server);
  await client.s3.createBucket(name, false);
  await client.s3.setVersioning(name, true);
}

describe.skipIf(!endpoint)('bucket events against a live server', () => {
  const bucket = `live-events-${Date.now()}`;

  it('adds, lists and removes subscriptions with the ARN of the running webhook target', async () => {
    const client = signedIn(endpoint ?? '');
    const arns = (await handler('ArnList')(call({}), client)) as { arns: string[] };
    expect(arns.arns.length, 'the server needs a running webhook target').toBeGreaterThan(0);
    const [arn] = arns.arns;
    await client.s3.createBucket(bucket, false);
    const params = { bucket_name: bucket };
    const list = async () => ((await handler('ListBucketEvents')(call({ params }), client)) as { events: { arn: string; events: string[]; prefix: string; suffix: string }[] }).events;
    expect(await list()).toEqual([]);

    await handler('CreateBucketEvent')(call({ params, body: { configuration: { arn, events: ['put', 'delete'], prefix: 'img/', suffix: '.png' } } }), client);
    await handler('CreateBucketEvent')(call({ params, body: { configuration: { arn, events: ['get', 'replica', 'ilm', 'scanner'], prefix: '', suffix: '' }, ignoreExisting: true } }), client);
    await handler('CreateBucketEvent')(call({ params, body: { configuration: { arn, events: ['get', 'replica', 'ilm', 'scanner'], prefix: '', suffix: '' }, ignoreExisting: true } }), client);
    expect((await list()).map((event) => [event.events, event.prefix, event.suffix])).toEqual([
      [['put', 'delete'], 'img/', '.png'],
      [['get', 'replica', 'ilm', 'scanner'], '', ''],
    ]);
    await expect(handler('CreateBucketEvent')(call({ params, body: { configuration: { arn, events: ['put', 'delete'], prefix: 'img/', suffix: '.png' } } }), client)).rejects.toMatchObject({ status: 409 });
    await expect(handler('CreateBucketEvent')(call({ params, body: { configuration: { arn: 'arn:minio:sqs::nope:webhook', events: ['put'] } } }), client)).rejects.toMatchObject({ status: 400 });

    await handler('DeleteBucketEvent')(call({ params: { ...params, arn }, body: { events: ['put', 'delete'], prefix: 'img/', suffix: '.png' } }), client);
    expect((await list()).map((event) => event.events)).toEqual([['get', 'replica', 'ilm', 'scanner']]);
    await handler('DeleteBucketEvent')(call({ params: { ...params, arn }, body: { events: ['scanner', 'get', 'replica', 'ilm'], prefix: '', suffix: '' } }), client);
    expect(await list()).toEqual([]);
    await client.s3.deleteBucket(bucket);
  });
});

describe.skipIf(!endpoint || !endpointB || !targetHost)('bucket replication against two live servers', () => {
  const stamp = Date.now();
  const source = `live-repl-src-${stamp}`;
  const destination = `live-repl-dst-${stamp}`;

  it('makes the target and the rule, replicates an object, edits the rule and removes it with its target', async () => {
    await versionedBucket(endpointB ?? '', destination);
    await versionedBucket(endpoint ?? '', source);
    const client = signedIn(endpoint ?? '');
    const params = { bucket_name: source };

    const setup = (await handler('SetMultiBucketReplication')(
      call({
        body: {
          accessKey: user,
          secretKey: password,
          targetURL: `http://${targetHost}`,
          region: 'us-east-1',
          bucketsRelation: [{ originBucket: source, destinationBucket: destination }],
          priority: 1,
          prefix: 'docs/',
          replicateDeleteMarkers: true,
          replicateDeletes: true,
          replicateMetadata: true,
          replicateExistingObjects: false,
          healthCheckPeriod: 30,
          syncMode: 'async',
        },
      }),
      client,
    )) as { replicationState: { errorString: string }[] };
    expect(setup.replicationState.map((state) => state.errorString)).toEqual(['']);

    const rules = async () => ((await handler('GetBucketReplication')(call({ params }), client)) as { rules: { id: string; priority: number; prefix: string; destination: { bucket: string }; status: string }[] }).rules;
    const [rule] = await rules();
    expect(rule).toMatchObject({ priority: 1, prefix: 'docs/', destination: { bucket: destination }, status: 'Enabled' });
    expect(await client.admin.replicationTargets(source)).toHaveLength(1);

    const http = TestBed.inject(SignedHttp);
    await http.send('PUT', `/${source}/docs/a.txt`, { body: 'replicated' });
    await http.send('PUT', `/${source}/other/b.txt`, { body: 'not replicated' });
    let present = false;
    for (let attempt = 0; attempt < 30 && !present; attempt++) {
      await new Promise((resolve) => setTimeout(resolve, 500));
      const onB = signedIn(endpointB ?? '');
      present = (await onB.s3.list(destination, { prefix: '', versions: false, folders: false, limit: 10 })).objects.length > 0;
    }
    expect(present, 'the object has to arrive on the destination').toBe(true);
    const onB = signedIn(endpointB ?? '');
    const arrived = (await onB.s3.list(destination, { prefix: '', versions: false, folders: false, limit: 10 })).objects.map((object) => object.key);
    expect(arrived).toEqual(['docs/a.txt']);

    const again = signedIn(endpoint ?? '');
    await handler('UpdateMultiBucketReplication')(call({ params: { ...params, rule_id: rule.id }, body: { ruleState: false, priority: 4, prefix: 'docs/', tags: 'team=blue', replicateDeletes: true } }), again);
    expect((await handler('GetBucketReplicationRule')(call({ params: { ...params, rule_id: rule.id } }), again)) as object).toMatchObject({ status: 'Disabled', priority: 4, tags: 'team=blue' });

    await handler('DeleteAllReplicationRules')(call({ params }), again);
    expect(await rules()).toEqual([]);
    expect(await again.admin.replicationTargets(source)).toEqual([]);

    await again.s3.deleteBucket(source).catch(() => undefined);
    await signedIn(endpointB ?? '').s3.deleteBucket(destination).catch(() => undefined);
  }, 60_000);
});
