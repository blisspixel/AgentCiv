'use strict';

// Keep a single query implementation for the static page and offline readers.
const facets = {
  kind: 'Record type', lens: 'Discipline', status: 'Editorial status', state: 'Evidence or execution',
  topic: 'Topic', year: 'Year checked', source_type: 'Source type', read_depth: 'Read depth'
};
const words = value => value.toLowerCase().replace(/[^\p{L}\p{N}]+/gu, ' ').trim();
const label = value => value.replaceAll('_', ' ');
const compare = (a, b) => a < b ? -1 : a > b ? 1 : 0;
const byId = (a, b) => compare(a.id, b.id);

function checkIndex(data) {
  if (data.schema_version !== 1 || data.index_version !== 'agentciv-research-discovery/0.1-draft'
      || !/^sha256:[0-9a-f]{64}$/.test(data.snapshot) || !Array.isArray(data.records)
      || data.records.length > 20000 || data.records.length !== data.counts.records
      || !Number.isInteger(data.page_size) || data.page_size < 1 || data.page_size > 25) {
    throw new Error('Unsupported search snapshot');
  }
  return data;
}

// The browser always fetches one fixed index, independent of the query. The
// optional word codes are local to that snapshot. Bound expansion even for a
// corrupt response, and never interpret a code as an external reference.
function unpack(payload, snapshot) {
  if (!Array.isArray(payload) || payload.length !== 3 || payload[0] !== 'words-v1') {
    throw new Error('Unsupported search transport');
  }
  const [, dictionary, raw] = payload;
  const index = checkIndex(raw);
  if (snapshot !== index.snapshot || !Array.isArray(dictionary) || dictionary.length > 0xd800 - 96
      || !dictionary.every(word => typeof word === 'string' && !word.includes(' '))) {
    throw new Error('Invalid search dictionary or snapshot');
  }
  let budget = 25 * 1024 * 1024;
  for (const record of index.records) {
    const codes = record.text;
    if (typeof codes !== 'string' || !codes.length) throw new Error('Missing word codes');
    const parts = [];
    let decoded = '';
    for (let i = 0; i < codes.length; i++) {
      const word = dictionary[codes.charCodeAt(i) - 96];
      if (word === undefined) throw new Error('Unknown word code');
      budget -= word.length + 1;
      if (budget < 0) throw new Error('Search expansion exceeds limit');
      if (parts.length === 16384) {
        decoded += parts.join(' ') + ' ';
        parts.length = 0;
      }
      parts.push(word);
    }
    record.text = decoded + parts.join(' ');
  }
  return index;
}

function accepts(record, key, wanted) {
  if (key === 'lens') return record.lenses.some(v => wanted.has(v));
  if (key === 'year') return wanted.has(record.details.checked?.slice(0, 4));
  return wanted.has(record[key] ?? record.details[key]);
}

function exactId(record, q) {
  return record.id.toLowerCase() === q || record.details.identifier?.toLowerCase() === q
    || record.aliases?.some(id => id.toLowerCase() === q)
    || (record.edition && q.includes('@') && (record.id + '@' + record.edition).toLowerCase() === q);
}

// An earlier citation opens its history entry. Keep the current question,
// facets and neighborhood distinct from the requested edition.
function earlierCitation(record, q) {
  if (record.kind !== 'question' || !q.startsWith(record.id.toLowerCase() + '@')) return;
  const edition = q.slice(record.id.length + 1);
  const commit = record.details.earlier_editions?.[edition];
  if (edition !== record.edition && /^\d{4}-\d{2}-\d{2}-r[1-9]\d*$/.test(edition)
      && typeof commit === 'string' && /^[a-f0-9]{40}$/.test(commit)) {
    return {edition, commit};
  }
}

function search(index, params) {
  const q = (params.get('q') || '').trim().toLowerCase();
  const term = words(q);
  const terms = term.split(' ');
  if (q.length > 256 || terms.length > 16) return {error: 'Use at most 256 characters and 16 terms.'};
  if (q && !term) return {error: 'Enter a letter or number.'};
  if (index.ambiguous_aliases.some(alias => alias.toLowerCase() === q)) {
    return {error: 'Ambiguous ID. Check the series in the evidence graph before citing this record.'};
  }
  const filters = Object.keys(facets).map(key => [key, new Set(params.getAll(key))])
    .filter(([, wanted]) => wanted.size);
  const sort = params.get('sort');
  const ranked = q && sort !== 'title' && sort !== 'date' && sort !== 'id';
  const qualified = /^(aciv:|dossier:|methods:|working-paper:|card:|issue:|study:)/.test(q);
  const phrase = /^[\w:.-]+[-:][\w:.-]+$/.test(q);
  const matches = [];
  for (const record of index.records) {
    if (!filters.every(([key, wanted]) => accepts(record, key, wanted))) continue;
    const historical = qualified && earlierCitation(record, q);
    const exact = historical || (q && exactId(record, q));
    // Keep slugs and qualified identifiers together. Scattered common
    // words in a long dossier are not evidence of an exact record hit.
    if (!exact && qualified) continue;
    if (q && !exact && (phrase
      ? !record.text.includes(term) : !terms.every(t => record.text.includes(t)))) continue;
    // No title normalization or relevance pass for explicit non-relevance sorts.
    let rank = 0;
    if (ranked) {
      const title = words(record.title);
      rank = exact ? 5 : title === term ? 4 : title.includes(term) ? 3
        : record.text.includes(term) ? 2 : 1;
    }
    const hit = historical ? {...record, historical, url: safePath(record.url + '#edition-' + historical.edition)} : record;
    matches.push({record: hit, rank});
  }
  matches.sort(({record: a, rank: x}, {record: b, rank: y}) => {
    if (sort === 'title') return compare(a.title.toLowerCase(), b.title.toLowerCase()) || byId(a, b);
    if (sort === 'date') return compare(b.details.checked || '', a.details.checked || '') || byId(a, b);
    return (sort === 'id' ? 0 : y - x) || byId(a, b);
  });
  const pages = Math.max(1, Math.ceil(matches.length / index.page_size));
  const page = Math.min(pages, Math.max(1, Math.trunc(Number(params.get('page'))) || 1));
  const start = (page - 1) * index.page_size;
  return {total: matches.length, page, pages, records: matches.slice(start, start + index.page_size).map(m => m.record)};
}

function linksFor(index, graph, id) {
  if (graph.schema_version !== 1 || graph.index_version !== index.index_version
      || graph.snapshot !== index.snapshot || graph.revision !== index.revision) {
    throw new Error('Mismatched research snapshots');
  }
  const group = graph.neighborhoods[id];
  if (!Array.isArray(group?.neighbors) || group.neighbors.length > 25) throw new Error('Invalid links');
  return group;
}

function safePath(url) {
  if (!url.startsWith('/') || !/^\/research\/[a-z0-9-]+(\.md)?(#[a-zA-Z0-9._-]+)?$/.test(url)) {
    throw new Error('Unexpected record URL');
  }
  return url;
}

function element(tag, text, style) {
  const node = document.createElement(tag);
  if (text) node.textContent = text;
  if (style) node.className = style;
  return node;
}

function link(text, target) {
  const node = element('a', text);
  node.href = target.startsWith('#') ? target : safePath(target);
  return node;
}

function fragment(params, key, value) {
  const copy = new URLSearchParams(params);
  if (value) copy.set(key, value);
  else copy.delete(key);
  return '#' + copy;
}

async function read(path) {
  const response = await fetch(path, {credentials: 'omit', redirect: 'error'});
  if (!response.ok) throw new Error('Unavailable snapshot');
  return response.json();
}

function result(record, params, triggers) {
  const item = element('li');
  const title = element('h2');
  const earlier = record.historical;
  const heading = earlier ? record.title + ' (superseded ' + earlier.edition + ')' : record.title;
  title.append(link(heading, record.url));
  if (earlier) {
    item.append(element('p', 'Earlier catalog at ' + earlier.commit.slice(0, 8) + '. The summary, links and status below describe the current edition.'));
  }
  const details = record.details;
  const tags = [record.kind, record.status, record.state, details.authorization, details.checked];
  item.append(element('p', label(tags.filter(Boolean).join(' / ')), 'rs-meta'), title,
    element('code', record.id + (record.edition ? '@' + record.edition : '')),
    element('p', record.summary));
  if (details.citation) item.append(element('p', details.citation + ' / ' + details.locator, 'rs-meta'));
  if (details.limit) item.append(element('p', 'Limit: ' + details.limit));
  const related = link(earlier ? 'Current related records' : 'Related records', fragment(params, 'id', record.id));
  related.ariaLabel = related.textContent + ' for ' + record.title;
  triggers.set(record.id, related);
  item.append(related, ' / ', link(earlier ? 'Current Markdown' : 'Markdown', record.markdown_url));
  return item;
}

async function start() {
  const get = id => document.getElementById('rs-' + id);
  const app = get('app');
  const index = app.dataset.packed
    ? unpack(await read('/research-search-pack.json'), app.dataset.packed)
    : checkIndex(await read(app.dataset.index));
  const records = new Map(index.records.map(r => [r.id, r]));
  get('revision').textContent = 'Source revision ' + index.revision;
  const controls = [];
  const detail = get('detail');
  let graph;
  let pendingGraph;
  let generation = 0;
  let returnTo;
  for (const [key, name] of Object.entries(facets)) {
    const choices = index.facets[key];
    if (!choices.length) continue;
    const group = element('details');
    const heading = element('summary', name);
    group.append(heading);
    const boxes = [];
    for (const option of choices) {
      const box = element('input');
      box.type = 'checkbox';
      box.name = key;
      box.value = option.value;
      boxes.push(box);
      const row = element('label');
      row.append(box, label(option.label) + ' (' + option.count + ')');
      group.append(row);
    }
    get('facets').append(group);
    controls.push({key, name, heading, boxes});
  }

  async function showLinks(params, record, {origin, onPage}, current) {
    detail.hidden = !record;
    if (!record) {
      detail.replaceChildren();
      return;
    }
    const next = new URLSearchParams(params);
    if (origin) next.set('via', origin);
    detail.className = 'rs-panel';
    // A copied neighborhood may be valid even when the query has no hits.
    const notice = 'This record is outside the current results page.';
    detail.ariaLabel = onPage ? 'Related records' : 'Related records. ' + notice;
    detail.replaceChildren(link('Back to results', '#' + params));
    if (!onPage) detail.append(element('p', notice));
    detail.append(element('h2', record.title),
      element('p', 'One step from this record, across all filters. Follow a link to explore another step.'),
      element('code', record.id + ' / ' + index.revision));
    detail.focus();
    try {
      let loaded = graph;
      if (!loaded) {
        pendingGraph ??= read(app.dataset.neighborhoods).finally(() => { pendingGraph = undefined; });
        loaded = await pendingGraph;
      }
      // Reuse a matching read even after Back. A mismatched pair must
      // remain retryable on the next selection.
      const group = linksFor(index, loaded, record.id);
      graph = loaded;
      if (current !== generation) return;
      const list = element('ul');
      for (const edge of group.neighbors) {
        const neighbor = records.get(edge.id);
        const row = element('li');
        const reason = (edge.direction === 'in' ? 'Incoming' : 'Outgoing') + ' / ' + label(edge.relation);
        row.append(element('strong', reason + ' '), link(neighbor.title, neighbor.url),
          element('p', [edge.note, edge.locator, edge.independence_warning].filter(Boolean).join(' ')),
          link('Explore ' + edge.id, fragment(next, 'id', edge.id)));
        list.append(row);
      }
      if (group.neighbors.length) detail.append(list);
      else detail.append(element('p', 'No direct links to other indexed records.'));
      if (group.omitted) detail.append(element('p', group.omitted + ' more links in the full graph.'));
      detail.append(link('Full evidence graph', '/research/graph'));
    } catch {
      if (current === generation) detail.append(element('p', 'Matching links unavailable. Reload or open the evidence graph.'));
    }
  }

  // A graph step changes id and via only. Keep exactly one rendered page
  // and its focus targets instead of searching the whole catalog again.
  let displayed;
  let renderedHash;
  function render(reason) {
    renderedHash = location.hash;
    const params = new URLSearchParams(location.hash.slice(1));
    get('q').value = params.get('q') || '';
    get('sort').value = params.get('sort') || 'relevance';
    for (const {key, name, heading, boxes} of controls) {
      const active = params.getAll(key);
      for (const box of boxes) box.checked = active.includes(box.value);
      heading.textContent = name + (active.length ? ' (' + active.length + ')' : '');
    }
    const status = get('status');
    // Only rendered results can be return targets. Carry the original through
    // further graph steps without adding it to the query or the result links.
    const via = params.get('via');
    const id = params.get('id');
    params.delete('via');
    params.delete('id');
    const query = params.toString();
    if (displayed?.query !== query) {
      const page = search(index, params);
      const triggers = new Map();
      get('results').replaceChildren(...(page.records || []).map(r => result(r, params, triggers)));
      const pager = get('pager');
      pager.replaceChildren();
      if (page.page > 1) pager.append(link('Previous', fragment(params, 'page', page.page - 1)));
      if (page.page < page.pages) pager.append(link('Next', fragment(params, 'page', page.page + 1)));
      displayed = {query, page, triggers};
    }
    const {page, triggers} = displayed;
    status.textContent = page.error || (page.total
      ? page.total + (page.total === 1 ? ' match' : ' matches') + ' / Page ' + page.page + ' of ' + page.pages
      : 'No matches. Try fewer terms or clear the filters.');
    // An invalid query must not send a reader straight to a stale selection.
    const record = page.error ? undefined : records.get(id);
    const missing = id && !record && !page.error;
    if (missing) status.textContent = 'Selected record unavailable in this snapshot. ' + status.textContent;
    const origin = triggers.has(via) ? via : id;
    const target = !id && returnTo?.query === query ? triggers.get(returnTo.id) : undefined;
    returnTo = record && triggers.has(origin) ? {id: origin, query} : undefined;
    void showLinks(params, record, {origin: returnTo?.id, onPage: triggers.has(id)}, ++generation);
    // Surface a copied query error on arrival. Leave focus in the form while typing.
    if (!record && (reason === 'navigate' || (reason === 'load' && (page.error || missing)))) {
      (target || status).focus();
    }
  }

  function update() {
    const params = new URLSearchParams();
    if (get('q').value) params.set('q', get('q').value);
    if (get('sort').value !== 'relevance') params.set('sort', get('sort').value);
    for (const {key, boxes} of controls) for (const box of boxes) if (box.checked) params.append(key, box.value);
    history.replaceState(null, '', params.size ? '#' + params : location.pathname);
    render('edit');
  }
  get('q').addEventListener('input', update);
  get('sort').addEventListener('change', update);
  get('facets').addEventListener('change', update);
  get('form').addEventListener('submit', event => { event.preventDefault(); get('status').focus(); });
  get('clear').addEventListener('click', () => {
    history.replaceState(null, '', location.pathname);
    render('edit');
    get('q').focus();
  });
  // Handle a fragment change as soon as it is announced. A queued hashchange
  // must not replace the focused result after navigation or a newer edit.
  function navigate() {
    if (location.hash !== renderedHash) render('navigate');
  }
  window.addEventListener('popstate', navigate);
  window.addEventListener('hashchange', navigate);
  app.hidden = false;
  render('load');
  document.getElementById('browse').hidden = true;
  get('load').hidden = true;
}

if (typeof module !== 'undefined') {
  module.exports = {checkIndex, unpack, search, linksFor, safePath, start};
} else {
  start().catch(() => {
    document.getElementById('rs-app').hidden = true;
    document.getElementById('rs-load').textContent = 'Search unavailable. Browse the records below.';
  });
}
