// Writes data/scriptlets.json, the small scripts that uBlock's rules name (`##+js(...)`), in the form the ad-block
// engine takes. They run inside pages, so they are kept here at one version and never fetched while lector runs.
//
//   git clone https://github.com/gorhill/uBlock && node tools/scriptlets.mjs uBlock
//
// uBlock Origin is GPL-3.0, by Raymond Hill and its contributors.
import { writeFileSync } from 'node:fs';
import { resolve } from 'node:path';

const { builtinScriptlets } = await import(resolve(process.argv[2], 'src/js/resources/scriptlets.js'));
const resources = builtinScriptlets.map(s => ({
  name: s.name,
  aliases: s.aliases ?? [],
  kind: { mime: s.name.endsWith('.fn') ? 'fn/javascript' : 'application/javascript' },
  content: Buffer.from(s.fn.toString()).toString('base64'),
  dependencies: s.dependencies ?? [],
  // Only the lists of uBlock itself may use the scripts that can do more.
  ...(s.requiresTrust ? { permission: 1 } : {}),
}));
writeFileSync(new URL('../data/scriptlets.json', import.meta.url), JSON.stringify(resources, null, 1) + '\n');
console.log(resources.length, 'scriptlets');
