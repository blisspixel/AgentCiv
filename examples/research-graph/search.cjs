'use strict';
// Use local files only. Never execute code from a downloaded research snapshot.
const fs = require('node:fs');
const path = require('node:path');
const {createHash} = require('node:crypto');
const {checkIndex, search, linksFor, safePath} = require('../../website/research-search.js');

function read(dir, name) {
  const file = path.join(dir, name);
  const stat = fs.lstatSync(file);
  if (!stat.isFile() || stat.size > 25 * 1024 * 1024) throw new Error('Invalid snapshot file: ' + name);
  return JSON.parse(fs.readFileSync(file, 'utf8'));
}

function run(dir, fragment) {
  const params = new URLSearchParams(fragment.replace(/^#/, ''));
  const index = checkIndex(read(dir, 'research-search.json'));
  const graph = read(dir, 'research-neighborhoods.json');
  const {index_version, revision, records, facets, ambiguous_aliases, snapshot} = index;
  const bytes = JSON.stringify([index_version, revision, records, facets, ambiguous_aliases, graph.neighborhoods]);
  const actual = 'sha256:' + createHash('sha256').update(bytes).digest('hex');
  if (snapshot !== actual || graph.snapshot !== snapshot || graph.revision !== revision
      || graph.schema_version !== 1 || graph.index_version !== index_version) {
    throw new Error('Download both indexes from the same revision and verify their contents.');
  }
  const page = search(index, params);
  if (page.error) throw new Error(page.error);
  const results = page.records.map(({id, kind, title, status, state, url, edition, historical, details}) => ({
    id, kind, title, status, state, edition, ...(historical ? {historical} : {}), identifier: details.identifier, url: safePath(url)
  }));
  const id = params.get('id');
  if (id && !records.some(r => r.id === id)) throw new Error('Unknown record ID');
  const neighborhood = id ? linksFor(index, graph, id) : undefined;
  return {snapshot, revision, total: page.total, page: page.page, pages: page.pages, results, neighborhood};
}

if (require.main === module) {
  try {
    if (process.argv.length !== 4) throw new Error('Usage: node search.cjs DIRECTORY "q=continuity&kind=question"');
    process.stdout.write(JSON.stringify(run(process.argv[2], process.argv[3])) + '\n');
  } catch (error) {
    console.error(error.message);
    process.exitCode = 2;
  }
}
module.exports = {run};
