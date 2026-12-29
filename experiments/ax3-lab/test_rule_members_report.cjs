// Check the serial log produced by test_rule_members_guest.sh.
'use strict';
const fs=require('node:fs'),assert=require('node:assert/strict');
const log=fs.readFileSync(process.argv[2],'utf8'),x={};
for(const [,name,body] of log.matchAll(/^REPORT (\w+) (.+)$/gm)){
  x[name]=JSON.parse(Buffer.from(body,'base64'));
}
assert.match(log,/TEST rc=0/);
const personal='5ef5ef0364b6939c',root='0000000000000000';
const winner=(trace,target,owner,editor)=>{
  const hit=trace.steps.find(step=>step.state==='match');
  assert.equal(hit.target,target);
  assert.equal(hit.scenario_id,owner);
  assert.equal(hit.rule_id,editor);
  assert.match(hit.rule_uid,/^[0-9a-f]{32}$/);
  return hit.rule_uid;
};
const pc=winner(x.pc443,'REJECT',personal,'pc-only');
const office=winner(x.office443,'DIRECT',personal);
const mixed=winner(x.office8443,'REJECT',personal,'mixed');
const common=winner(x.shared443,'REJECT',root,'shared');
assert.equal(new Set([pc,office,common,mixed]).size,4);
assert.deepEqual(x.pc.rules.map(r=>r.rule_uid),[pc,office]);
assert.deepEqual(x.office.rules.map(r=>r.rule_uid),[mixed,office]);
assert(!x.applied.rules.some(r=>r.rule_uid===pc));
assert(x.applied.rules.some(r=>r.rule_uid===mixed));
assert(x.applied.rules.some(r=>r.rule_uid===common));
assert.equal(x.applied.rule_book[pc].editor,'pc-only');
assert.equal(x.applied.personal[personal].branches.length,2);
assert.equal(x.domainspc.rows[0].domain,'demo.example.org');
assert.equal(x.domainspc.rows[0].rule_uid,pc);
assert.equal(x.domainsoffice.total,0);
assert.equal(x.domainsmain.rows[0].rule_uid,common);
assert.equal(x.routesoffice.count,0);
assert.equal(x.routespc.scenario_id,personal);
assert.equal(x.routespc.rows[0].target,'REJECT');
assert.equal(x.routespc.rows[0].key,'routes:private');
assert.equal(x.routespc.rows[0].metric,77);
assert.equal(x.routespc.rows[0].router_metric,null);
assert.equal(x.routesmain.scenario_id,root);
assert.equal(x.routesmain.rows[0].target,'DIRECT');
assert.equal(x.routesmain.rows[0].key,'routes:main');
assert.equal(x.routesmain.rows[0].metric,88);
assert.deepEqual(x.applied.personal[personal].channels,['DIRECT']);
assert.equal(winner(x.movedpc,'DIRECT',personal),office);
assert.equal(winner(x.movedoffice,'REJECT',personal,'pc-only'),pc);
console.log('PASS client and subnet share a scenario and channel with separate rule lists. Moving membership retained the rule ID.');
