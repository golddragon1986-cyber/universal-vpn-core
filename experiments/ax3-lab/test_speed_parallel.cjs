// Exercise the real test loop and framed transport. Only the TLS transform,
// clock and panel HTTP responses are fixtures. No request leaves this process.
'use strict';
const fs=require('node:fs'),vm=require('node:vm'),path=require('node:path');
const assert=require('node:assert/strict');
const client=fs.readFileSync(path.join(__dirname,'rust/src/speed_client.js'),'utf8');
const mib=1048576;
// Confirm the time and volume caps apply independently, including 0 = unlimited.
{
  const scope={window:{},TextDecoder,TextEncoder};
  vm.runInNewContext(client.replace('window.clientSpeedTest=one;','window.pick=adaptiveStreams;'),scope);
  for(const [ping,seconds,mib,expected] of [
    [24,20,0,4],[25,20,0,8],[69,20,0,8],[70,20,0,16],[94,0,160,16],
    [94,5,0,4],[94,10,160,8],[94,20,80,8],[94,20,20,4],[94,20,5,1]
  ])assert.equal(scope.window.pick(ping,{seconds,mib}),expected)
}
async function scenario(choice,stopAt,fail=false,family=0,mismatch=false){
  let streams=choice||1;
  const starts=[];
  const job=new AbortController(),route='CHANNEL-test',seen={},state={},inbox=[];
  let now=0,timer,opened=0,closed=0,pending,reading=false,peak=0,queued=0;
  const makeEngine=()=>{
    let initial=true;
    return {ready:()=>true,flush:()=>initial?(initial=false,[Uint8Array.of(1,2)]):[],send:v=>[v],receive:v=>[v]}
  };
  const drain=()=>{
    if(!pending||!inbox.length)return;
    const complete=pending;pending=null;
    complete({value:inbox.shift(),done:false})
  };
  const reader={read:async()=>{
    assert(!reading);reading=true;
    try{return await new Promise(resolve=>{pending=resolve;drain()})}
    finally{reading=false}
  },cancel:async()=>{}};
  function enqueue(lane,buf){
    if(streams===1)inbox.push(buf);
    else{
      const frames=[];
      for(let i=0;i<buf.length;i+=32000){
        const part=buf.subarray(i,i+32000);
        frames.push(Buffer.from([lane,part.length>>8,part.length&255]),part)
      }
      const wire=Buffer.concat(frames);
      inbox.push(wire.subarray(0,1),wire.subarray(1,2),wire.subarray(2,300),wire.subarray(300))
    }
    drain()
  }
  async function fetch(url,options){
    let data=Buffer.from(await options.body.arrayBuffer()).subarray(16);
    if(url.endsWith('/close')){closed++;return {ok:true}}
    if(url.endsWith('/open')){
      opened++;
      const n=data.readUInt16BE(),cfg=JSON.parse(data.subarray(2,2+n).toString());
      if(choice===0)streams=opened===1?1:8;
      assert.equal(cfg.limits.streams,streams);
      assert.equal(cfg.limits.family,family);
      assert.equal(data.length-2-n,streams===1?2:4*streams);
      if(stopAt==='connect')job.abort();
      options.signal.throwIfAborted();
      return {ok:true,body:{getReader:()=>reader}}
    }
    if(url.endsWith('/path'))return {ok:true,json:async()=>({ok:true,route,streams,chains:[route]})};
    assert.equal(url,'/api/speed/send');
    const lane=streams===1?0:data[0];
    assert(lane<streams);
    if(streams>1)data=data.subarray(1);
    const head=data.subarray(0,data.indexOf('\r\n\r\n')).toString();
    const urlPath=head.split(' ')[1],up=head.startsWith('POST');
    const bytes=Number(urlPath.split('=')[1]||0);
    if(streams>=8){
      if(starts.length)assert(now-starts.at(-1)>=(up?50:80),'requests not spaced');
      starts.push(now);
    }
    if(bytes){
      if(streams>=8&&!seen[up?'up':'down'])assert(bytes>=512*1024);
      const phase=up?'up':'down';
      (seen[phase]??=new Set()).add(lane);
      peak=Math.max(peak,++queued);
      await new Promise(resolve=>setImmediate(resolve));
      queued--;
      if(stopAt===phase)job.abort();
      options.signal.throwIfAborted()
    }
    const status=fail&&bytes&&lane===2?(fail===429?'429 Too Many Requests\r\nRetry-After: 75':'403 Forbidden'):'200 OK';
    const ip=family===6&&!(mismatch&&lane===2)?'2001:db8::1':'192.0.2.1';
    const body=urlPath==='/cdn-cgi/trace'?Buffer.from('ip='+ip+'\ncolo=FRA\n'):Buffer.alloc(up?0:bytes);
    now+=!choice&&opened===1?90:4;
    enqueue(lane,Buffer.concat([Buffer.from('HTTP/1.1 '+status+'\r\nContent-Length: '+body.length+'\r\n\r\n'),body]));
    return {ok:true}
  }
  const scope={window:{makeEngine},fetch,TextDecoder,TextEncoder,AbortController,AbortSignal,Blob,crypto:require('node:crypto').webcrypto,
    performance:{now:()=>now},
    setTimeout:(cancel,ms)=>ms<=80?setImmediate(()=>{now+=ms;cancel()}):timer={at:now+ms,cancel},
    clearTimeout:id=>{if(id===timer)timer=null;else clearImmediate(id)}};
  vm.runInNewContext(client.replaceAll('await engine(timeout.signal)','window.makeEngine()'),scope);
  const run=scope.window.clientSpeedTest(route,{active:'fixture',revision:1},job.signal,d=>Object.assign(state,d),{seconds:10,mib:40,streams:choice,family});
  if(stopAt)await assert.rejects(run,e=>e.name==='AbortError');
  else if(mismatch){await assert.rejects(run,/Запрошен IPv6, Cloudflare видит IPv4/);assert.equal(peak,0)}
  else if(fail===429){
    await assert.rejects(run,/Cloudflare · HTTP 429 · down · 75/);
    const calls=starts.length;
    await new Promise(resolve=>setImmediate(resolve));
    assert.equal(starts.length,calls);
    assert.equal(seen.up,undefined)
  }
  else if(fail)await assert.rejects(run,/Cloudflare · HTTP 403 · down/);
  else{
    await run;
    assert.equal(state.phase,'done');
    if(streams<8)assert.equal(peak,streams);
    assert.equal(state.streams,streams);
    assert.equal(seen.down.size,streams);assert.equal(seen.up.size,streams);
    assert.equal(state.downBytes,24*mib);assert.equal(state.upBytes,16*mib);
  }
  assert.equal(opened,choice===0?2:1);assert.equal(closed,opened);assert.equal(timer,null)
}
(async()=>{
  const watchdog=setTimeout(()=>{throw Error('test deadlock')},9000);
  for(const n of [1,4,8,16]){
    for(const phase of ['connect','down','up',null])await scenario(n,phase)
  }
  await scenario(4,null,true);
  await scenario(16,null,429);
  await scenario(8,null,false,6,true);
  await scenario(16,null,false,4);
  await scenario(0,null,false,6);
  clearTimeout(watchdog);
  console.log('PASS auto + 1/4/8/16, IPv4/IPv6 and mixed family rejection, shared 24/16 MiB, split and coalesced frames, cancellation, single-lane 403')
})().catch(err=>{console.error(err);process.exit(1)});
