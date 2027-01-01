'use strict';
const assert = require('node:assert/strict');
const test = require('node:test');
const fs = require('node:fs');
const path = require('node:path');
const {run} = require('../../../examples/research-graph/search.cjs');
const {checkIndex, unpack, search, linksFor, safePath, start} = require('../../../website/research-search.js');
const index = checkIndex(require('../../../website/dist/research-search.json'));
const graph = require('../../../website/dist/research-neighborhoods.json');
const continuity = 'aciv:q:continuity';
const governing = 'aciv:q:governing-intelligence';
const preferences = 'aciv:src:tagliabue-dung-2026-probing-preferences';
const query = (q, filters = '') => search(index, new URLSearchParams('q=' + encodeURIComponent(q) + '&' + filters));

test('real catalog lookups, exact aliases, editions, author, dissent and correction', () => {
  for (const [q, id] of [
    [continuity, continuity], ['aciv:q:continuity@2026-12-24-r2', continuity], ['METHODS:Q11', continuity], ['issue:668', governing],
    ['arXiv:2509.07961v2', preferences], ['Leonard Dung', preferences],
    ['2026-12-24-r2', continuity], ['synthetic correction', continuity],
    ['study:missing-grant-pilot-0.3', 'aciv:study:missing-grant-pilot-0-3'],
    ['objection', continuity], ['NIST AI 100-1', 'aciv:src:nist-ai-rmf-1-0-core']
  ]) assert.equal(query(q).records[0]?.id, id, q);
  assert.equal(query('2509.07961v2', 'kind=source&read_depth=selected_sections&source_type=preprint&year=2026').records[0].id, preferences);
  const source = query(preferences).records[0];
  assert.match(source.details.locator, /section 3/);
  assert.match(source.details.limit, /conscious experience/);
  assert.ok(linksFor(index, graph, governing).neighbors.some(n => n.relation === 'cites_source' && n.locator));
  assert.ok(linksFor(index, graph, continuity).neighbors.some(n => n.relation === 'mixed_outcome_study'));
  assert.match(query('q08').error, /Ambiguous/);
  for (const q of ['aciv:q:continuity@1900-01-01-r1', 'private-canary-z9', 'may-a-mind-be-read', '<img onerror=alert(99)>']) {
    assert.equal(query(q).total, 0, q);
  }
});

test('only published dossiers enter search, the graph and article routes', () => {
  const library = path.join(__dirname, '../../../docs/research-library');
  const catalog = fs.readFileSync(path.join(library, 'README.md'), 'utf8');
  const rows = [...catalog.matchAll(/^\| \[.+?\]\(([a-z0-9-]+)\.md\) \| [^|]+ \| `(draft-unreviewed|reviewed|published)` \|/gm)];
  assert.deepEqual(rows.map(row => row[1] + '.md').sort(),
    fs.readdirSync(library).filter(name => name.endsWith('.md') && name !== 'README.md').sort());
  // A public article can mention the same episode, and a canonical
  // question can share a title with a separate unpublished dossier.
  const publicMatches = new Map([
    ['the-measure-of-a-man', ['dossier:meaningful-exit-in-different-futures']],
    ['who-may-govern-intelligence', ['aciv:q:governing-intelligence']]
  ]);
  for (const [, slug, status] of rows) {
    const published = status === 'published';
    const id = 'dossier:' + slug;
    assert.equal(query(id).total, Number(published), id);
    assert.equal(Object.hasOwn(graph.neighborhoods, id), published, id);
    if (!published) {
      const matches = query(slug);
      const expected = publicMatches.get(slug) || [];
      assert.equal(matches.total, expected.length, slug);
      assert.deepEqual(matches.records.map(r => r.id), expected, slug);
    }
    for (const ext of ['.html', '.md']) {
      const article = path.join(__dirname, '../../../website/dist/research', slug + ext);
      assert.equal(fs.existsSync(article), published, article);
    }
  }
});

test('one chatbot dossier links three trial editions and a separate editorial comparison', () => {
  const slug = 'human-effects-of-chatbot-use';
  const id = 'dossier:' + slug;
  const companion = 'dossier:what-warrants-an-inference-about-digital-experience';
  const hit = query(slug, 'kind=dossier&lens=aciv:lens:cognitive-and-behavioral').records[0];
  assert.equal(hit.id, id);
  assert.equal(hit.status, 'published');
  assert.equal(hit.details.checked, '2026-12-31');
  assert.equal(hit.url, '/research/' + slug);
  assert.equal(hit.markdown_url, hit.url + '.md');
  assert.equal(query('Table S32', 'kind=dossier').records[0].id, id);
  const table = 'https://arxiv.org/html/2503.17473v3#S12.T32';
  for (const ext of ['.html', '.md']) {
    const article = fs.readFileSync(path.join(__dirname, '../../../website/dist/research', slug + ext), 'utf8');
    assert.ok(article.includes(ext === '.html' ? 'href="' + table + '"' : '](' + table + ')'));
    assert.match(article, /December 31, 2026 publication/);
  }
  for (const [owner, other, direction] of [[id, companion, 'out'], [companion, id, 'in']]) {
    const edge = linksFor(index, graph, owner).neighbors.find(n => n.id === other);
    assert.equal(edge.relation, 'reading_companion');
    assert.equal(edge.direction, direction);
    assert.match(edge.independence_warning, /Editorial pairing/);
  }
});

test('source citations and dossier links retain the reviewed arXiv edition', () => {
  const {sources} = require('../../../website/dist/research-sources.json');
  const read = name => fs.readFileSync(path.join(__dirname, '../../../website/dist/research', name), 'utf8');
  const shelf = read('sources.html');
  const markdown = read('sources.md');
  const experience = 'what-warrants-an-inference-about-digital-experience';
  for (const [version, dossier, onShelf] of [
    ['2509.07961v2', experience, true],
    ['2604.13051v1', experience, true],
    ['2610.07186v1', experience, true],
    ['2608.23641v1', experience, false],
    ['2602.08208v1', 'play-relationships-and-shared-meaning', false],
    ['2503.17473v1', 'human-effects-of-chatbot-use', false],
    ['2503.17473v2', 'human-effects-of-chatbot-use', false],
    ['2503.17473v3', 'human-effects-of-chatbot-use', false]
  ]) {
    const url = 'https://arxiv.org/abs/' + version;
    const html = read(dossier + '.html');
    const md = read(dossier + '.md');
    assert.ok(html.includes('href="' + url + '"'), version);
    assert.ok(md.includes('](' + url + ')'), version);
    if (!onShelf) continue;
    const source = sources.find(item => item.identifier === 'arXiv:' + version);
    assert.equal(source.primary_url, url);
    assert.ok(shelf.includes('href="' + url + '"'), version);
    assert.ok(markdown.includes('](' + url + ')'), version);
    const citation = [...shelf.matchAll(/<textarea readonly[^>]*>([^<]+)<\/textarea>/g)]
      .map(match => match[1]).find(text => text.includes(source.id));
    assert.ok(citation?.includes(source.identifier) && citation.includes('&#10;' + url + '&#10;'), version);
    assert.equal(query(source.identifier).records[0].id, source.id);
  }
});

test('published network mathematics proposals are discoverable without inflating reviewed evidence', () => {
  const independent = 'aciv:q:swarm-independent-sources';
  const connectivity = 'aciv:q:growing-room-connectivity';
  for (const q of ['math', 'mathematics', 'network mathematics']) {
    const hits = query(q).records;
    for (const id of [independent, connectivity]) {
      const hit = hits.find(r => r.id === id);
      assert.ok(hit, q + ': ' + id);
      assert.equal(hit.kind, 'question');
      assert.equal(hit.status, 'published');
      assert.match(hit.summary, /Published open proposal \(not run\)/);
      assert.ok(fs.existsSync(path.join(__dirname, '../../../website/dist', hit.url.slice(1) + '.html')));
      assert.ok(fs.existsSync(path.join(__dirname, '../../../website/dist', hit.markdown_url.slice(1))));
      assert.equal(safePath(hit.url), hit.url);
    }
  }
  assert.deepEqual(query('methods:Q08').records.map(r => r.id), [independent]);
  assert.deepEqual(query('methods:Q35').records.map(r => r.id), [connectivity]);
  assert.match(query('Q08').error, /Ambiguous/);
  assert.equal(query('working-paper:q08').total, 0);
  assert.equal(query('aciv:q:swarm-independent-sources@1900-01-01-r1').total, 0);
  assert.equal(query('private-canary-z9').total, 0);
  assert.equal(query('notarealresearchterm-xyz987').total, 0);
  assert.equal(query('math', 'kind=question&status=reviewed').total, 0);
  const open = query('math', 'kind=question&status=published');
  assert.deepEqual(open.records.map(r => r.id).sort(), [connectivity, independent].sort());
  assert.equal(open.records.find(r => r.id === independent).state, 'synthetic_and_mechanics');
  assert.equal(open.records.find(r => r.id === connectivity).state, 'none_yet');
  assert.ok(linksFor(index, graph, independent).neighbors.some(n =>
    n.id === connectivity && n.relation === 'related_question' && n.direction === 'out'));
  assert.ok(linksFor(index, graph, connectivity).neighbors.some(n =>
    n.id === independent && n.relation === 'related_question' && n.direction === 'in'));
  const result = run(path.resolve(__dirname, '../../../website/dist'), '#q=math&id=' + independent);
  assert.deepEqual(result.results.map(r => r.id), query('math').records.map(r => r.id));
  assert.deepEqual(result.neighborhood, linksFor(index, graph, independent));
});

test('each discipline filter returns exactly its published graph records across pages', () => {
  const catalog = require('../../../website/dist/research-graph.json');
  const kinds = new Set(['question', 'source', 'dossier', 'study']);
  const records = catalog.nodes.filter(node => kinds.has(node.node_kind));
  const fixture = {...index, page_size: 2};
  for (const lens of catalog.lenses) {
    const expected = records.filter(node => node.lenses.includes(lens.id)).map(node => node.id);
    const facet = index.facets.lens.find(item => item.value === lens.id);
    assert.equal(facet?.count ?? 0, expected.length, lens.id);
    const actual = [];
    for (let page = 1; page <= Math.max(1, Math.ceil(expected.length / fixture.page_size)); page++) {
      const params = new URLSearchParams({lens: lens.id, sort: 'id', page: String(page)});
      const result = search(fixture, params);
      assert.equal(result.total, expected.length, lens.id);
      actual.push(...result.records.map(record => record.id));
    }
    assert.deepEqual(actual.sort(), expected.sort(), lens.id);
  }
  assert.deepEqual(index.records.map(r => r.id).sort(), records.map(n => n.id).sort());
});

test('filter union, intersection, zero results, stable sorting and page boundaries', () => {
  const selected = query('', 'kind=question&kind=source&status=reviewed&sort=title');
  assert.deepEqual(selected.records.map(r => r.id), [continuity, governing]);
  assert.equal(query('', 'kind=question&kind=source').total, index.counts.questions + index.counts.sources);
  assert.equal(query('', 'kind=question&kind=source&year=1900').total, 0);
  const latest = query('', 'sort=date').records;
  assert.ok(latest[0].details.checked && !latest.at(-1).details.checked);
  const fixture = {...index, page_size: 2};
  const page = search(fixture, new URLSearchParams('sort=id&page=2'));
  assert.deepEqual(page.records, index.records.slice(2, 4));
  assert.equal(search(fixture, new URLSearchParams('page=999')).page, page.pages);
  assert.match(query('word '.repeat(17)).error, /16 terms/);
  assert.match(query('x'.repeat(257)).error, /256/);
  assert.match(query('***').error, /letter/);
});

test('reject unsupported snapshots, mixed versions and unsafe targets', () => {
  for (const patch of [{schema_version: 2}, {page_size: 26}, {snapshot: ''}, {records: []}]) {
    assert.throws(() => checkIndex({...index, ...patch}));
  }
  assert.throws(() => linksFor(index, {...graph, snapshot: 'changed'}, governing));
  assert.throws(() => linksFor(index, graph, 'constructor'));
  for (const target of ['javascript:alert(1)', '//outside', '/\\outside', '/research/../api', '/research/%2f', '/research/evil?name=x']) {
    assert.throws(() => safePath(target), target);
  }
  for (const record of index.records) {
    assert.equal(safePath(record.url), record.url);
    assert.equal(safePath(record.markdown_url), record.markdown_url);
  }
});

// Exercise the actual event handlers offline without adding a DOM dependency.
class Element {
  children = [];
  events = {};
  dataset = {};
  append(...children) { this.children.push(...children); }
  replaceChildren(...children) { this.children = children; }
  focus() { this.focused = true; }
  addEventListener(type, handle) { this.events[type] = handle; }
}

async function openSearch(hash = '', packed) {
  const nodes = new Map();
  const get = key => {
    if (!nodes.has(key)) nodes.set(key, new Element());
    return nodes.get(key);
  };
  get('rs-app').dataset = {index: '/research-search.json', neighborhoods: '/research-neighborhoods.json'};
  if (packed) get('rs-app').dataset.packed = index.snapshot;
  global.document = {createElement: () => new Element(), getElementById: get};
  global.window = new Element();
  global.location = {hash, pathname: '/research-search'};
  global.history = {replaceState: (_a, _b, url) => { location.hash = url.startsWith('#') ? url : ''; }};
  const requests = [];
  global.fetch = async (path, options) => {
    assert.equal(options.credentials, 'omit');
    requests.push(path);
    return {ok: true, json: () => path === '/research-search-pack.json' ? packed
      : path === '/research-search.json' ? index : graph};
  };
  await start();
  return {get, requests};
}

function packForTest(source) {
  const ids = new Map();
  const copy = structuredClone(source);
  for (const record of copy.records) {
    record.text = record.text.split(' ').map(word => {
      if (!ids.has(word)) ids.set(word, String.fromCharCode(96 + ids.size));
      return ids.get(word);
    }).join('');
  }
  return ['words-v1', [...ids.keys()], copy];
}

test('fixed browser transport preserves all words, order and the graph snapshot', async () => {
  const long = structuredClone(index);
  long.records[0].text += '  mémoire 記憶'.repeat(20000) + ' endmarker';
  const decoded = unpack(packForTest(long), index.snapshot);
  assert.deepEqual(decoded, long);
  for (const q of ['endmarker', 'mémoire 記憶', 'mathematics', 'methods:Q08', 'Q08']) {
    const params = new URLSearchParams({q});
    assert.deepEqual(search(decoded, params), search(long, params));
  }
  const {get, requests} = await openSearch('#q=math', packForTest(index));
  assert.equal(get('rs-results').children.length, 2);
  assert.deepEqual(requests, ['/research-search-pack.json']);
  assert.deepEqual(linksFor(decoded, graph, continuity), graph.neighborhoods[continuity]);
});

test('damaged word codes, excessive expansion and stale snapshots fail closed', () => {
  const broken = (word, text, snapshot = index.snapshot) =>
    unpack(['words-v1', [word], {...index, counts: {records: 1}, records: [{text}]}], snapshot);
  assert.throws(() => unpack(null, index.snapshot), /Unsupported/);
  assert.throws(() => broken('abc', 'a'), /Unknown/);
  assert.throws(() => broken('abc', ''), /Missing/);
  assert.throws(() => broken('a b', 'a'), /dictionary/);
  assert.throws(() => broken('abc', 'a', 'wrong'), /snapshot/);
  assert.throws(() => broken('a'.repeat(4096), String.fromCharCode(96).repeat(6400)), /expansion/);
});

test('superseded citations open the pinned history entry without duplicating the question', async () => {
  const edition = '2026-12-24-r2';
  const q = continuity + '@' + edition;
  const url = '/research/q-continuity#edition-' + edition;
  const commit = '02a1074bb6bf76958eeeb62520799a081053a724';
  const page = query(q);
  assert.equal(page.total, 1);
  assert.deepEqual(page.records[0].historical, {edition, commit});
  assert.equal(page.records[0].url, url);
  assert.equal(page.records[0].edition, '2027-01-01-r3');
  assert.equal(query(q, 'kind=source').total, 0);
  assert.equal(query(continuity + '@2026-12-24-r1').total, 0);
  assert.equal(query('methods:Q06@' + edition).total, 0);
  const current = query(continuity + '@2027-01-01-r3').records[0];
  assert.equal(current.historical, undefined);
  assert.equal(current.url, '/research/q-continuity');
  const bad = structuredClone(current);
  bad.details.earlier_editions[edition] = 'not-a-pin';
  assert.equal(search({...index, records: [bad]}, new URLSearchParams({q})).total, 0);
  const {get, requests} = await openSearch('#q=' + encodeURIComponent(q));
  const row = get('rs-results').children[0];
  assert.match(row.children[0].textContent, /02a1074b.*current edition/);
  const link = row.children.find(node => node.children?.[0]?.href === url).children[0];
  assert.match(link.textContent, /superseded 2026-12-24-r2/);
  assert.ok(row.children.some(node => node.textContent === 'Current related records'));
  assert.deepEqual(requests, ['/research-search.json']);
});

test('copied ambiguous queries focus the warning without interrupting typing', async () => {
  for (const suffix of ['', '&id=' + governing]) {
    const {get, requests} = await openSearch('#q=%20q08%20' + suffix);
    const status = get('rs-status');
    assert.match(status.textContent, /Ambiguous/);
    assert.ok(status.focused);
    assert.ok(get('rs-detail').hidden);
    status.focused = false;
    get('rs-q').value = 'Q08';
    get('rs-q').events.input();
    assert.match(status.textContent, /Ambiguous/);
    assert.equal(status.focused, false);
    assert.deepEqual(requests, ['/research-search.json']);
  }
});

test('graph links outside this page remain usable and visibly distinct from matches', async () => {
  const {get} = await openSearch('#q=methods%3AQ35&kind=source&id=' + governing);
  const detail = get('rs-detail');
  const outside = () => detail.children.some(node => node.textContent?.includes('outside the current results page'));
  assert.match(get('rs-status').textContent, /No matches/);
  assert.ok(!detail.hidden && detail.focused && outside());
  assert.match(detail.ariaLabel, /outside the current results page/);
  location.hash = '#q=math&via=aciv:q:swarm-independent-sources&id=' + governing;
  window.events.hashchange();
  assert.ok(outside());
  location.hash = '#q=math&id=aciv:q:swarm-independent-sources';
  window.events.hashchange();
  assert.ok(!outside());
  assert.doesNotMatch(detail.ariaLabel, /outside the current results page/);
});

test('search and navigation keep input in fragments, fetch only fixed paths and restore state', async () => {
  const {get, requests} = await openSearch();
  assert.ok(!get('rs-status').focused);
  assert.equal(get('browse').hidden, true);
  assert.equal(get('rs-results').children.length, Math.min(index.page_size, index.counts.records));
  get('rs-q').value = 'math';
  get('rs-q').events.input();
  assert.equal(location.hash, '#q=math');
  assert.equal(get('rs-results').children.length, query('math').records.length);
  get('rs-q').value = 'issue:668';
  get('rs-q').events.input();
  assert.equal(location.hash, '#q=issue%3A668');
  assert.equal(get('rs-results').children.length, 1);
  assert.deepEqual(requests, ['/research-search.json']);
  location.hash += '&id=' + governing;
  window.events.hashchange();
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(get('rs-detail').hidden, false);
  assert.equal(get('rs-detail').children.at(-1).href, '/research/graph');
  assert.deepEqual(requests, ['/research-search.json', '/research-neighborhoods.json']);
  // Invalid queries must not surface a linked record as an apparent answer.
  location.hash = '#q=Q08&id=' + governing;
  window.events.hashchange();
  assert.match(get('rs-status').textContent, /Ambiguous/);
  assert.ok(get('rs-detail').hidden);
  assert.equal(get('rs-detail').children.length, 0);

  // Open the second result and follow its edge to the first. Back to results
  // should land on the same trigger without replacing the results.
  const queryHash = '#q=math&kind=question';
  const related = () => get('rs-results').children[1].children.find(n => n.textContent === 'Related records');
  location.hash = queryHash;
  window.events.hashchange();
  const trigger = related();
  assert.match(trigger.ariaLabel, /Related records for Can a swarm/);
  location.hash = trigger.href;
  window.events.hashchange();
  const detail = get('rs-detail');
  const find = (node, text) => {
    if (node.textContent?.startsWith(text)) return node;
    for (const child of node.children || []) {
      const match = find(child, text);
      if (match) return match;
    }
  };
  assert.equal(related(), trigger);
  location.hash = find(detail, 'Explore aciv:q:growing-room-connectivity').href;
  window.events.hashchange();
  assert.equal(related(), trigger);
  assert.ok(find(detail, 'aciv:q:growing-room-connectivity / '));
  location.hash = find(detail, 'Back to results').href;
  assert.equal(location.hash, queryHash);
  window.events.hashchange();
  assert.equal(related(), trigger);
  assert.ok(related().focused);
  assert.equal(related().href, trigger.href);

  get('rs-clear').events.click();
  assert.equal(location.hash, '');
  assert.ok(get('rs-q').focused && get('rs-detail').hidden);
  get('rs-facets').children[0].children[1].children[0].checked = true;
  get('rs-facets').events.change();
  assert.match(location.hash, /kind=dossier/);
  assert.equal(get('rs-results').children.length, index.counts.dossiers);
  get('rs-form').events.submit({preventDefault() {}});
  assert.ok(get('rs-status').focused);
  get('rs-sort').value = 'title';
  get('rs-sort').events.change();
  assert.match(location.hash, /sort=title/);
  global.fetch = async () => ({ok: false});
  await assert.rejects(start(), /Unavailable/);
});

test('offline queries verify both files and agree on the edition, status and typed links', t => {
  const dir = path.resolve(__dirname, '../../../website/dist');
  const response = run(dir, '#q=methods:Q06&id=' + continuity);
  assert.deepEqual(response.results.map(r => r.id), [continuity]);
  assert.equal(response.results[0].edition, '2027-01-01-r3');
  const prior = run(dir, '#q=aciv:q:continuity@2026-12-24-r2').results[0];
  assert.equal(prior.edition, response.results[0].edition);
  assert.equal(prior.url, '/research/q-continuity#edition-2026-12-24-r2');
  assert.deepEqual(prior.historical, {
    edition: '2026-12-24-r2', commit: '02a1074bb6bf76958eeeb62520799a081053a724'
  });
  assert.equal(response.results[0].status, 'reviewed');
  assert.deepEqual(response.neighborhood, graph.neighborhoods[continuity]);
  assert.equal(response.snapshot, index.snapshot);
  assert.throws(() => run(dir, 'q=Q08'), /Ambiguous/);
  assert.throws(() => run(dir, 'id=unknown'), /Unknown/);
  const scratch = fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'aciv-search-'));
  t.after(() => fs.rmSync(scratch, {recursive: true}));
  fs.writeFileSync(path.join(scratch, 'research-search.json'), JSON.stringify(index));
  const changed = structuredClone(graph);
  changed.neighborhoods[continuity].neighbors[0].note = 'tampered';
  fs.writeFileSync(path.join(scratch, 'research-neighborhoods.json'), JSON.stringify(changed));
  assert.throws(() => run(scratch, ''), /same revision/);
  assert.throws(() => run(path.join(scratch, 'missing'), 'q=missing'));
});

test('the static entrance remains usable when Worker-first routes return 429', async () => {
  const root = path.resolve(__dirname, '../../..');
  const config = fs.readFileSync(path.join(root, 'services/bulletin/wrangler.toml'), 'utf8');
  const routes = JSON.parse(config.match(/^run_worker_first = (.+)$/m)[1]);
  const files = new Map();
  const request = name => {
    // The checked route list is positive-only, with at most one wildcard.
    if (routes.some(rule => path.matchesGlob(name, rule) ||
        (rule.endsWith('/*') && name.startsWith(rule.slice(0, -1))))) return 429;
    const file = name === '/research-search' ? name + '.html' : name;
    files.set(name, fs.readFileSync(path.join(root, 'website/dist', file), 'utf8'));
    return 200;
  };
  assert.equal(request('/research/search'), 429);
  assert.equal(request('/research-search'), 200);
  const html = files.get('/research-search');
  for (const [, asset] of html.matchAll(/(?:src|data-index|data-neighborhoods|rel="(?:stylesheet|icon)"[^>]*?href)="([^"]+)"/g)) {
    assert.equal(request(asset), 200);
  }
  assert.deepEqual([...files.keys()].sort(), ['/favicon.svg', '/research-neighborhoods.json',
    '/research-search', '/research-search.js', '/research-search.json', '/style.css']);
  const downloaded = checkIndex(JSON.parse(files.get('/research-search.json')));
  const hit = search(downloaded, new URLSearchParams('q=arXiv:2509.07961v2')).records[0];
  assert.equal(hit.id, preferences);
  assert.equal(hit.details.identifier, 'arXiv:2509.07961v2');
  assert.equal(JSON.parse(files.get('/research-neighborhoods.json')).snapshot, downloaded.snapshot);
});

test('a stale selection cannot pass for a query result or disclose an excluded record', async () => {
  const {get, requests} = await openSearch('#q=math&kind=question&id=excluded-example');
  const status = get('rs-status');
  assert.match(status.textContent, /Selected record unavailable in this snapshot/);
  assert.doesNotMatch(status.textContent, /excluded-example/);
  assert.ok(status.focused && get('rs-detail').hidden);
  assert.equal(get('rs-results').children.length, query('math', '&kind=question').records.length);
  assert.deepEqual(requests, ['/research-search.json']);
  get('rs-q').events.input();
  assert.doesNotMatch(status.textContent, /unavailable/);
});

test('a stale selection updates the warning without replacing the page or caching other queries', async () => {
  const hash = '#q=math&kind=question';
  const {get, requests} = await openSearch(hash);
  const rows = get('rs-results');
  const original = rows.children[0];
  const go = next => {
    location.hash = next;
    window.events.hashchange();
  };
  go(hash + '&id=excluded-example');
  assert.equal(rows.children[0], original);
  assert.match(get('rs-status').textContent, /Selected record unavailable/);
  go(hash + '&status=nonexistent');
  assert.equal(rows.children.length, 0);
  assert.doesNotMatch(get('rs-status').textContent, /unavailable/);
  go(hash);
  assert.equal(rows.children.length, query('math', 'kind=question').records.length);
  assert.notEqual(rows.children[0], original);
  go(hash + '&sort=title');
  assert.match(rows.children[0].children.find(n => n.textContent === 'Related records').href, /sort=title/);
  go('#q=Q08');
  assert.equal(rows.children.length, 0);
  assert.match(get('rs-status').textContent, /Ambiguous/);
  assert.deepEqual(requests, ['/research-search.json']);
});

test('a mismatched graph does not poison the next explicit selection', async () => {
  const {get} = await openSearch();
  const detail = get('rs-detail');
  let reads = 0;
  global.fetch = async () => ({
    ok: true, json: () => ++reads === 1 ? {...graph, snapshot: 'stale'} : graph
  });
  const select = async hash => {
    location.hash = hash;
    window.events.hashchange();
    await new Promise(resolve => setImmediate(resolve));
  };
  await select('#id=' + continuity);
  assert.ok(detail.children.some(node => node.textContent?.includes('links unavailable')));
  assert.ok(!detail.children.some(node => node.href === '/research/graph'));
  assert.equal(reads, 1);
  await select('');
  await select('#id=' + continuity);
  assert.equal(reads, 2);
  assert.ok(detail.children.some(node => node.href === '/research/graph'));
  await select('#id=' + governing);
  assert.equal(reads, 2);
});

test('returning before the graph arrives keeps the panel closed and the matching data reusable', async () => {
  const {get} = await openSearch();
  const reads = [];
  global.fetch = async () => new Promise(resolve => reads.push(resolve));
  location.hash = '#id=' + continuity;
  window.events.hashchange();
  location.hash = '';
  window.events.hashchange();
  reads[0]({ok: true, json: () => graph});
  await new Promise(resolve => setImmediate(resolve));
  assert.ok(get('rs-detail').hidden);
  assert.equal(get('rs-detail').children.length, 0);
  location.hash = '#id=' + governing;
  window.events.hashchange();
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(reads.length, 1);
  assert.ok(get('rs-detail').children.some(c => c.href === '/research/graph'));
});

test('rapid graph switches share a pending read, keep the latest choice and allow retry', async () => {
  const {get} = await openSearch();
  const detail = get('rs-detail');
  const select = id => {
    location.hash = '#id=' + id;
    window.events.hashchange();
  };
  const reads = [];
  global.fetch = async () => new Promise(resolve => reads.push(resolve));
  select(continuity);
  select(governing);
  assert.equal(reads.length, 1);
  reads[0]({ok: false});
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(detail.children.filter(c => c.textContent?.includes('links unavailable')).length, 1);
  select(continuity);
  select(governing);
  assert.equal(reads.length, 2);
  reads[1]({ok: true, json: () => graph});
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(detail.children.filter(c => c.href === '/research/graph').length, 1);
  assert.ok(detail.children.some(c => c.textContent?.startsWith(governing + ' / ')));
});

test('a queued Back hashchange cannot replace the results of a newer edit', async () => {
  const {get} = await openSearch('#q=math&kind=question&id=aciv:q:growing-room-connectivity');
  // Back changes the fragment immediately, but the browser queues hashchange.
  location.hash = '#q=math&kind=question';
  get('rs-q').value = 'mathematics';
  get('rs-q').events.input();
  const related = () => get('rs-results').children[0].children.find(n => n.textContent === 'Related records');
  const trigger = related();
  trigger.focus();
  window.events.hashchange();
  assert.equal(related(), trigger);
  assert.ok(!get('rs-status').focused);
  assert.equal(location.hash, '#q=mathematics&kind=question');
  location.hash = trigger.href;
  window.events.hashchange();
  assert.ok(!get('rs-detail').hidden && get('rs-detail').focused);
  location.hash = '#q=mathematics&kind=question';
  window.events.hashchange();
  assert.ok(get('rs-detail').hidden && related().focused);
});

test('Back restores the trigger once even if hashchange arrives after focus moves', async () => {
  const {get} = await openSearch('#q=math&kind=question&id=aciv:q:growing-room-connectivity');
  location.hash = '#q=math&kind=question';
  window.events.popstate();
  const trigger = get('rs-results').children[0].children.find(n => n.textContent === 'Related records');
  assert.ok(get('rs-detail').hidden && trigger.focused);
  trigger.focused = false;
  get('rs-q').focus();
  window.events.hashchange();
  assert.ok(get('rs-results').children[0].children.includes(trigger));
  assert.ok(!trigger.focused && !get('rs-status').focused);
});

test('all catalog studies retain outcomes, limitations and authorization in search', () => {
  const {studies} = require('../../../website/dist/research-studies.json');
  const expected = studies.map(study => [
    study.id, study.title, study.execution_state, study.authorization_state,
    study.observed_or_expected_outcome, study.remaining_uncertainty
  ]);
  const actual = [];
  const fixture = {...index, page_size: 3};
  for (let page = 1; page <= Math.max(1, index.records.length); page++) {
    const result = search(fixture, new URLSearchParams('kind=study&sort=id&page=' + page));
    for (const record of result.records) {
      actual.push([record.id, record.title, record.state, record.details.authorization,
        record.summary, record.details.limit]);
    }
    if (page === result.pages) break;
  }
  assert.equal(new Set(studies.map(study => study.id)).size, studies.length);
  assert.deepEqual(actual, expected.sort(([a], [b]) => a < b ? -1 : a > b ? 1 : 0));
});

test('independent fictional register separates absent, relabelled and stale study results', () => {
  const {experiment, compare} = require('../../../examples/research-graph/register-audit.cjs');
  const report = experiment();
  assert.deepEqual(report, experiment());
  const {complete, omitNull, omitAdverse, relabelNull, staleEdition, staleNotice, exactNotice} = report;
  const groups = Object.values(complete.strata).flatMap(group => Object.values(group));
  const stages = ['registered', 'commenced', 'completed', 'written', 'reviewed', 'eligible', 'visible'];
  assert.deepEqual(stages.map(stage => groups.reduce((sum, group) => sum + group[stage], 0)),
    [14, 13, 12, 11, 9, 8, 8]);
  for (const stratum of Object.values(complete.strata)) {
    for (const outcome of ['positive', 'null', 'adverse', 'inconclusive']) {
      assert.equal(stratum[outcome].exact, 1);
    }
  }
  assert.equal(complete.strata.A.null.reviewed, 2);
  assert.equal(complete.strata.A.failed.completed, 0);
  assert.equal(complete.strata.B.not_run.commenced, 0);
  const full = {eligible: 8, visible: 8, missing: 0, wrongEdition: 0, relabelled: 0, exact: 8, flagged: 0};
  const gap = {...full, visible: 7, missing: 1, exact: 7};
  assert.deepEqual(complete.totals, full);
  assert.deepEqual(omitNull.totals, gap);
  assert.deepEqual(omitAdverse.totals, gap);
  assert.equal(omitNull.strata.A.null.missing, 1);
  assert.equal(omitAdverse.strata.A.adverse.missing, 1);
  assert.deepEqual(relabelNull.totals, {...full, exact: 7, relabelled: 1});
  assert.equal(relabelNull.strata.A.null.relabelled, 1);
  assert.deepEqual(staleEdition.totals, {...full, exact: 7, wrongEdition: 1});
  assert.deepEqual(staleNotice, omitNull);
  assert.deepEqual(exactNotice.totals, {...gap, flagged: 1});
  for (const id of ['f09', 'f10', 'f11', 'f12', 'f13', 'f14', 'unknown']) {
    assert.throws(() => compare([[id, 'null']]), /^Error: Unexpected or duplicate projection$/);
  }
  assert.throws(() => compare([['f01', 'null'], ['f01', 'null']]), /duplicate projection/);
});
