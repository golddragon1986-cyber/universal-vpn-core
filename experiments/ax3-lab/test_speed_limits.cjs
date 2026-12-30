// Run the production client loop with a virtual clock and a local transport.
// Inspect the requests inside TLS separately from the panel's /open metadata.
'use strict';
const assert=require('node:assert/strict');
const fs=require('node:fs'),vm=require('node:vm'),path=require('node:path');
const js=fs.readFileSync(path.join(__dirname,'rust','src','speed_client.js'),'utf8');
const MiB=1024*1024;
async function measure(limits,bytesPerMs,deny=false){
  const route='CHANNEL-test',state={},requests=[];
  let now=0,timer,answer,closed=false;
  const tls={ready:()=>true,flush:()=>[],send:v=>[v],receive:v=>[v]};
  const reader={read:async()=>({value:answer,done:false}),cancel:async()=>{}};
  async function fetch(url,options){
    const data=Buffer.from(await options.body.arrayBuffer()).subarray(16);
    if(url==='/api/speed/open'){
      const cfg=JSON.parse(data.subarray(2,2+data.readUInt16BE()).toString());
      assert.deepEqual(cfg.limits,{...limits,streams:1});
      return {ok:true,body:{getReader:()=>reader}}
    }
    if(url==='/api/speed/path')return {ok:true,json:async()=>({ok:true,route,chains:[route]})};
    if(url==='/api/speed/close'){closed=true;return {ok:true}}
    assert.equal(url,'/api/speed/send');
    const end=data.indexOf('\r\n\r\n');
    assert(end>0);
    const head=data.subarray(0,end).toString();
    requests.push(head);
    const target=head.split(' ')[1],up=head.startsWith('POST '),trace=target==='/cdn-cgi/trace';
    const n=trace?0:Number(target.split('=')[1]);
    assert.equal(data.length-end-4,up?n:0);
    if(n===0)assert.equal(state.ping,undefined);
    now+=25+n/bytesPerMs;
    if(now>=timer.at){timer.cancel();options.signal.throwIfAborted()}
    const reject=deny&&target==='/__down?bytes=0';
    const body=trace?Buffer.from('ip=192.0.2.1\ncolo=FRA\n'):Buffer.alloc(up?0:n);
    const status=reject?'403 Forbidden':'200 OK';
    answer=Buffer.concat([Buffer.from('HTTP/1.1 '+status+'\r\nContent-Length: '+body.length+'\r\n\r\n'),body]);
    return {ok:true}
  }
  const scope={window:{tls},fetch,TextDecoder,TextEncoder,AbortController,AbortSignal,Blob,crypto:require('node:crypto').webcrypto,
    performance:{now:()=>now},setTimeout:(cancel,ms)=>timer={at:now+ms,cancel},clearTimeout:()=>timer={at:Infinity}};
  vm.runInNewContext(js.replaceAll('await engine(timeout.signal)','window.tls'),scope);
  const run=scope.window.clientSpeedTest(route,{active:'fixture',revision:1},new AbortController().signal,d=>Object.assign(state,d),limits);
  if(deny){
    await assert.rejects(run,/Cloudflare · HTTP 403 · ping/);
    assert.equal(state.ping,undefined);
    assert.equal(requests.length,2);
  }else{
    await run;
    assert.equal(state.phase,'done');
    assert(state.downBytes>0&&state.upBytes>0);
    assert.equal(requests.slice(1,7).filter(h=>h.startsWith('GET /__down?bytes=0 ')).length,6);
  }
  assert(closed);
  return {state,requests}
}
(async()=>{
  const both={seconds:10,mib:40};
  const fast=await measure(both,50000);
  const volume=await measure({seconds:0,mib:40},50000);
  const slow=await measure(both,1000);
  const time=await measure({seconds:10,mib:0},1000);
  for(const sample of [volume,slow,time]){
    assert.deepEqual(sample.requests.slice(0,7),fast.requests.slice(0,7));
  }
  assert.equal(fast.state.downBytes,24*MiB);
  assert.equal(fast.state.upBytes,16*MiB);
  assert.deepEqual(fast.requests,volume.requests);
  assert(slow.state.downBytes<24*MiB&&slow.state.upBytes<16*MiB);
  assert.deepEqual(slow.requests,time.requests);
  for(const limits of [both,{seconds:10,mib:0},{seconds:0,mib:40}])await measure(limits,1000,true);
  console.log('PASS client 10 s + 40 MiB, time and size separately, identical probes, 403 during ping')
})().catch(err=>{console.error(err);process.exitCode=1});
