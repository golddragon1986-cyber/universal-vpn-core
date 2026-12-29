// Register these files under /tmp of a disposable test rootfs only.
// No network or credentials are required. The guest mutates its own ephemeral settings.
'use strict';
const fs=require('node:fs'),path=require('node:path');
const cases=require('./test_mihomo_compat.json');
const coreReject=new Set(['mboth','mnoauth','hybad','snell6','ssbad','wgmissing']);
const panelReject=new Set([...coreReject,
  'shadowuser','trustboth','tuicboth','anyreal','tuicbad','sshpass','wgdup',
  'httpchain','tunnelmeta','direct','dns','rematch','dnslocal'
]);
module.exports=function register(put){
 const tests=cases;
 put('image/tmp/uvpnc-compat-guest','1');
 const revision={id:'0000000000000000',revision:1};
 for(const t of tests){
  const verdict=(rejected)=>rejected.has(t.id)?'reject':'ok';
  put('image/tmp/'+t.id+'.result',verdict(coreReject)+' '+verdict(panelReject));
  const row=t.panel_edit.args.row;
  const expected=row?.condition?t.core_config.rules[0]:({dnsh3:'dns-query#DIRECT&h3=true',dnsprivate:'https://dns.example.org/custom#DIRECT',dnsdoq:'quic://dns.example.org#DIRECT',dnssystem:'system://#DIRECT',dnsrcode:'rcode://name_error'})[t.id];
  if(expected)put('image/tmp/'+t.id+'.expect',expected);
  put('image/tmp/'+t.id+'.cfg',JSON.stringify(t.core_config));
  put('image/tmp/'+t.id+'.req',JSON.stringify({...t.panel_edit,...revision}));
  if(t.panel_edit.module==='network')put('image/tmp/'+t.id+'.del',JSON.stringify({module:'network',action:'remove',args:{kind:t.panel_edit.args.kind,key:t.id},...revision}));
 }
 put('image/tmp/names',tests.map(t=>t.id).join(' '));
 for(const op of ['discard','apply'])put('image/tmp/'+op+'.req',JSON.stringify(revision));
 put('image/tmp/go',fs.readFileSync(path.join(__dirname,'test_mihomo_compat_guest.sh'),'utf8').replaceAll('\r',''));
};
