// Generates src/app/api from ../swagger.yml: Swagger 2 -> OpenAPI 3 -> ng-openapi-gen.
// ng-openapi-gen drops an import when a schema is named like an operation (e.g. schema
// "getBucketRetentionConfig" vs operationId GetBucketRetentionConfig), so those schemas are
// renamed with a "Body" suffix on the way through.
import { spawnSync } from 'node:child_process';
import { writeFileSync } from 'node:fs';
import swagger2openapi from 'swagger2openapi';

const SOURCE = '../swagger.yml';
const INTERMEDIATE = '.openapi.json';

const lowerFirst = (name) => name[0].toLowerCase() + name.slice(1);

function operationIds(spec) {
  const ids = Object.values(spec.paths)
    .flatMap((path) => Object.values(path))
    .map((operation) => operation.operationId)
    .filter(Boolean);
  return new Set(ids.map(lowerFirst));
}

function renameClashingSchemas(spec) {
  const ids = operationIds(spec);
  const renames = Object.keys(spec.components.schemas).filter((name) => ids.has(lowerFirst(name)));
  let text = JSON.stringify(spec);
  for (const name of renames) {
    text = text.replaceAll(`"#/components/schemas/${name}"`, `"#/components/schemas/${name}Body"`);
    text = text.replace(new RegExp(`"${name}":\{`), `"${name}Body":{`);
  }
  return text;
}

const { openapi } = await swagger2openapi.convertFile(SOURCE, {});
writeFileSync(INTERMEDIATE, renameClashingSchemas(openapi));
const run = spawnSync('npx', ['ng-openapi-gen', '--config', 'ng-openapi-gen.json'], {
  stdio: 'inherit',
  shell: true,
});
process.exit(run.status ?? 1);
