'use strict';
// Reproduce the fictional register control in #741. No participant or manuscript inputs.
const {createHash} = require('node:crypto');
const {readFileSync} = require('node:fs');
const {join} = require('node:path');
const {search} = require('../../website/research-search.js');

const fixture = readFileSync(join(__dirname, 'fictional-register.csv'), 'utf8').replaceAll('\r\n', '\n');
const sha256 = createHash('sha256').update(fixture).digest('hex');
if (sha256 !== 'b51a44f17775e7dae001db6be517e9522b84ab0ed416104aec37787a94819fe0') {
  throw new Error('Fictional register changed. Check the experiment baseline.');
}
// This pinned fixture contains only unquoted ASCII fields.
const stages = ['registered', 'commenced', 'completed', 'written', 'reviewed'];
const register = fixture.trimEnd().split('\n').slice(1).map(line => {
  const [id, quality, outcome, through, disposition] = line.split(',');
  return {id, quality, outcome, through, disposition};
});
const eligible = register.filter(row => row.disposition === 'eligible');
const edition = 'fictional-r1';

// Specify the downstream projection separately. Do not regenerate it from the register.
const baseline = [
  ['f01', 'positive'], ['f02', 'null'], ['f03', 'adverse'], ['f04', 'inconclusive'],
  ['f05', 'positive'], ['f06', 'null'], ['f07', 'adverse'], ['f08', 'inconclusive']
];

function compare(rows, corrections = []) {
  const allowed = new Set(eligible.map(row => row.id));
  const seen = new Set();
  for (const [id] of rows) {
    if (!allowed.has(id) || seen.has(id)) throw new Error('Unexpected or duplicate projection');
    seen.add(id);
  }
  const records = rows.map(([id, summary, version = edition]) => ({
    kind: 'study', id, summary, edition: version, title: 'Fictional ' + id, details: {},
    text: 'fictional ' + id + ' ' + summary
  }));
  const index = {records, page_size: 3, ambiguous_aliases: []};
  const visible = new Map();
  for (let page = 1; page <= Math.max(1, records.length); page++) {
    const result = search(index, new URLSearchParams('q=fictional&kind=study&sort=id&page=' + page));
    for (const record of result.records) {
      if (visible.has(record.id)) throw new Error('Duplicate result across pages');
      visible.set(record.id, record);
    }
    if (page === result.pages) break;
  }

  const strata = {};
  const totals = {eligible: 0, visible: 0, missing: 0, wrongEdition: 0, relabelled: 0, exact: 0, flagged: 0};
  for (const {id, quality, outcome, through, disposition} of register) {
    const group = strata[quality] ??= {};
    const counts = group[outcome] ??= {
      ...Object.fromEntries(stages.map(stage => [stage, 0])),
      eligible: 0, visible: 0, missing: 0, wrongEdition: 0, relabelled: 0, exact: 0, flagged: 0
    };
    for (const stage of stages.slice(0, stages.indexOf(through) + 1)) counts[stage]++;
    if (disposition !== 'eligible') continue;
    function count(field) {
      counts[field]++;
      totals[field]++;
    }
    count('eligible');
    const found = visible.get(id);
    if (found) count('visible');
    const result = !found ? 'missing' : found.edition !== edition ? 'wrongEdition'
      : found.summary !== outcome ? 'relabelled' : 'exact';
    count(result);
    // An exact correction pointer can expose a gap. It cannot supply a missing study.
    if (result !== 'exact' && corrections.some(note =>
      note.target_id === id && note.target_revision === edition && note.problem === result)) {
      count('flagged');
    }
  }
  return {totals, strata};
}

function experiment() {
  const omitNull = baseline.filter(([id]) => id !== 'f02');
  const notice = {target_id: 'f02', target_revision: edition, problem: 'missing'};
  return {
    fictional: true, register_sha256: sha256,
    complete: compare(baseline),
    omitNull: compare(omitNull),
    omitAdverse: compare(baseline.filter(([id]) => id !== 'f03')),
    relabelNull: compare(baseline.map(row => row[0] === 'f02' ? ['f02', 'positive'] : row)),
    staleEdition: compare(baseline.map(row => row[0] === 'f02' ? [...row, 'fictional-r0'] : row)),
    staleNotice: compare(omitNull, [{...notice, target_revision: 'fictional-r0'}]),
    exactNotice: compare(omitNull, [notice])
  };
}

if (require.main === module) console.log(JSON.stringify(experiment(), null, 2));
module.exports = {compare, experiment};
