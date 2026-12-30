// Client-side HTTPS. One route lease and one traffic budget per test.
// Each stream keeps its own TLS connection for both transfers.
(()=>{
'use strict';
const utf8=new TextEncoder(),text=new TextDecoder(),MiB=1048576;
const error=msg=>{throw Error(window.uiText?.(msg)||msg)};
let module;
async function engine(signal){
  if(!module){
    const r=await fetch('/assets/browser_tls.wasm',{signal,cache:'no-store',redirect:'error'});
    if(!r.ok)error('Не удалось загрузить модуль HTTPS');
    module=await WebAssembly.compile(await r.arrayBuffer())
  }
  let api;
  const bytes=(p,n)=>new Uint8Array(api.memory.buffer,p,n);
  const fields=()=>new DataView(api.memory.buffer);
  const wasi={
    environ_get:()=>0,environ_sizes_get:(a,b)=>{fields().setUint32(a,0,true);fields().setUint32(b,0,true);return 0},
    random_get:(p,n)=>{crypto.getRandomValues(bytes(p,n));return 0},
    clock_time_get:(id,precision,p)=>{
      const ms=id===0?Date.now():performance.now();
      fields().setBigUint64(p,BigInt(Math.floor(ms*1e6)),true);return 0
    },
    fd_write:()=>8,proc_exit:()=>error('Ошибка HTTPS в браузере')
  };
  api=(await WebAssembly.instantiate(module,{wasi_snapshot_preview1:wasi})).exports;
  api._initialize();
  const addr=api.buffer();
  function pump(op,n=0){
    const result=api.tls(op,n);
    if(result===-2)error('Ошибка TLS. Проверьте сертификат и время на устройстве.');
    if(result<0)error('Ошибка HTTPS в браузере');
    return result
  }
  pump(0);
  const drain=op=>{
    const parts=[];
    for(let n;(n=pump(op));)parts.push(bytes(addr,n).slice());
    return parts
  };
  function process(op,value){
    const parts=[];
    for(let i=0;i<value.length;){
      const size=Math.min(32768,value.length-i);
      bytes(addr,size).set(value.subarray(i,i+size));
      const n=pump(op,size);
      if(!n)error('Ошибка HTTPS в браузере');
      i+=n;
      parts.push(...drain(op===2?3:1))
    }
    return parts
  }
  return {ready:()=>pump(5),flush:()=>drain(1),receive:v=>process(2,v),send:v=>process(4,v)}
}
function concat(chunks){
  const out=new Uint8Array(chunks.reduce((n,c)=>n+c.length,0));
  let i=0;for(const c of chunks){out.set(c,i);i+=c.length}
  return out
}
// Cloudflare can supply either delta-seconds or an HTTP date. Use its own
// Date for the latter so clock skew on the client does not shorten the pause.
function retryAfter(headers){
  const raw=headers.get('retry-after')||'';
  const date=Date.parse(headers.get('date'));
  const seconds=/^\d+$/.test(raw)?Number(raw):
    (/^[a-z]{3},/i.test(raw)?Math.ceil((Date.parse(raw)-(Number.isFinite(date)?date:Date.now()))/1000):NaN);
  return Number.isSafeInteger(seconds)&&seconds>0&&seconds<1e9?seconds:120
}
function parseHeader(value,path){
  const i=value.indexOf('\r\n\r\n');
  if(i<0){if(value.length>16384)error('Некорректный ответ Cloudflare');return}
  const lines=value.slice(0,i).split('\r\n'),code=Number(lines.shift().split(' ')[1]);
  const headers=new Map(lines.map(l=>[l.slice(0,l.indexOf(':')).toLowerCase(),l.slice(l.indexOf(':')+1).trim()]));
  if(code===403||code===429){
    // Store only the phase and the official challenge signal. A local API
    // denial is handled separately by post() and must never be labelled here.
    const phase=path==='/cdn-cgi/trace'?'trace':path==='/__down?bytes=0'?'ping':path.startsWith('/__up?')?'up':'down';
    if(code===429)throw Error('Cloudflare · HTTP 429 · '+phase+' · '+retryAfter(headers));
    const challenge=headers.get('cf-mitigated')==='challenge'?' · challenge':'';
    throw Error('Cloudflare · HTTP 403 · '+phase+challenge)
  }
  if(code!==200)throw Error('Cloudflare · HTTP '+code);
  const length=Number(headers.get('content-length'));
  if(!Number.isSafeInteger(length)||length<0||length>8*MiB||headers.has('transfer-encoding'))error('Некорректный ответ Cloudflare');
  return {length,offset:i+4,headers}
}
// Parallel TLS connections share one streaming response. Only one reader pulls
// from fetch. Frames may be split anywhere, including inside the header.
function demux(reader,count,signal){
  const queues=Array.from({length:count},()=>[]);
  let pending,offset=0,lane=0,remaining=0;
  const header=new Uint8Array(3);
  async function pump(){
    const {value,done}=await reader.read();
    if(done)error('Канал закрыл соединение с Cloudflare');
    for(let i=0;i<value.length;){
      if(!remaining){
        while(offset<3&&i<value.length)header[offset++]=value[i++];
        if(offset<3)break;
        offset=0;lane=header[0];remaining=header[1]*256+header[2];
        if(lane>=count||!remaining||remaining>32768)error('Некорректный ответ Cloudflare')
      }
      const n=Math.min(remaining,value.length-i);
      if(n)queues[lane].push(value.subarray(i,i+n));
      remaining-=n;i+=n
    }
  }
  return async index=>{
    if(count===1){
      const {value,done}=await reader.read();
      if(done)error('Канал закрыл соединение с Cloudflare');
      return value
    }
    while(!queues[index].length){
      signal.throwIfAborted();
      if(!pending)pending=pump().finally(()=>{pending=null});
      await pending
    }
    return queues[index].shift()
  }
}

function channel(tls,index,count,take,post,signal){
  const send=parts=>post('send',count===1?parts:[Uint8Array.of(index),...parts]);
  async function read(){
    signal.throwIfAborted();
    const parts=tls.receive(await take(index));
    const outgoing=tls.flush();
    if(outgoing.length)await send(outgoing);
    return parts
  }
  async function request(path,body,progress){
    const verb=body?'POST':'GET',trace=path==='/cdn-cgi/trace';
    const payload=body?'Content-Type: application/octet-stream\r\nContent-Length: '+body.length+'\r\n':'';
    const head=verb+' '+path+' HTTP/1.1\r\nHost: speed.cloudflare.com\r\nAccept-Encoding: identity\r\nConnection: keep-alive\r\n'+payload+'\r\n';
    const started=performance.now(),parts=tls.send(utf8.encode(head));
    if(body)parts.push(...tls.send(body));
    await send(parts);
    let response,prelude=new Uint8Array(),received=0;
    const captured=[];
    do{
      for(let chunk of await read()){
        if(!response){
          prelude=concat([prelude,chunk]);
          response=parseHeader(new TextDecoder('latin1').decode(prelude),path);
          if(!response)continue;
          if(trace&&response.length>4096)error('Некорректный ответ Cloudflare');
          chunk=prelude.subarray(response.offset)
        }
        received+=chunk.length;
        if(trace)captured.push(chunk);
        if(received>response.length)error('Некорректный ответ Cloudflare');
        progress?.(received,performance.now()-started)
      }
    }while(!response||received<response.length);
    return {ms:performance.now()-started,received,headers:response.headers,body:trace?text.decode(concat(captured)):''}
  }
  return {request,handshake:async()=>{while(!tls.ready())await read()}}
}

// Serialize only the start of each HTTP request. Recalculate the spacing
// when a timer fires late instead of catching up with a burst of requests.
function requestPacer(signal){
  let pending=Promise.resolve(),last=-Infinity;
  return gap=>{
    const next=pending.then(async()=>{
      signal.throwIfAborted();
      const wait=Math.ceil(last+gap-performance.now());
      if(wait>0)await new Promise((resolve,reject)=>{
        const id=setTimeout(()=>{signal.removeEventListener('abort',cancel);resolve()},wait);
        function cancel(){clearTimeout(id);reject(signal.reason)}
        signal.addEventListener('abort',cancel,{once:true})
      });
      signal.throwIfAborted();
      last=performance.now()
    });
    pending=next.catch(()=>{});
    return next
  }
}

// Limit the number of handshakes for short or low-volume runs. For a longer
// transfer a larger window of concurrent requests helps on high-latency paths.
function adaptiveStreams(ping,{seconds,mib}){
  const latency=ping<25?4:ping<70?8:16;
  const time=seconds===5?4:seconds===10?8:16;
  const size=!mib||mib>=160?16:mib>=40?8:mib>=10?4:1;
  return Math.min(latency,time,size)
}
async function one(route,view,signal,update,limits={seconds:10,mib:40,streams:4}){
  let streams=limits.streams??1;
  if(streams===0){
    update({phase:'calibrate'});
    const ping=await session(route,view,signal,()=>{},{...limits,streams:1},true);
    signal.throwIfAborted();
    streams=adaptiveStreams(ping,limits);
    update({phase:'connect'})
  }
  update({streams});
  return session(route,view,signal,update,{...limits,streams},false)
}

async function session(route,view,signal,update,limits,calibrate){
  const count=limits.streams??1;
  const family=limits.family??0;
  if(![1,4,8,16].includes(count)||![0,4,6].includes(family))error('Недопустимый запрос замера');
  const token=crypto.getRandomValues(new Uint8Array(16));
  const timeout=new AbortController();
  let reader,opening=false,closing,expired=false;
  function close(){
    if(opening&&!closing)closing=post('close').catch(()=>{});
    return closing
  }
  function cancel(){
    timeout.abort();
    void close()
  }
  function expire(){expired=true;cancel()}
  signal.throwIfAborted();
  signal.addEventListener('abort',cancel,{once:true});
  let clock=setTimeout(expire,30000);
  async function post(action,parts=[]){
    const closing=action==='close';
    const response=await fetch('/api/speed/'+action,{
      method:'POST',credentials:'same-origin',cache:'no-store',redirect:'error',
      headers:{'X-Uvpnc-Auth':'1','Content-Type':'application/octet-stream'},
      signal:closing?AbortSignal.timeout(4000):timeout.signal,keepalive:closing,
      body:new Blob([token,...parts])
    });
    if(!response.ok){
      const msg=await response.json().catch(()=>({}));
      error(msg.message||('HTTP '+response.status))
    }
    return response
  }
  try{
    const engines=[await engine(timeout.signal)];
    while(engines.length<count)engines.push(await engine(timeout.signal));
    timeout.signal.throwIfAborted();
    const options=utf8.encode(JSON.stringify({id:view.active,revision:view.revision,route,limits}));
    const length=n=>Uint8Array.of(n>>8,n&255);
    const hello=engines.flatMap(tls=>{
      const bytes=concat(tls.flush());
      return count===1?[bytes]:[length(bytes.length),bytes]
    });
    opening=true;
    const start=await post('open',[length(options.length),options,...hello]);
    reader=start.body.getReader();
    const take=demux(reader,count,timeout.signal);
    const lanes=engines.map((tls,i)=>channel(tls,i,count,take,post,timeout.signal));
    await Promise.all(lanes.map(lane=>lane.handshake()));
    const request=lanes[0].request;
    const pace=count>=8?requestPacer(timeout.signal):null;
    async function trace(lane){
      if(pace)await pace(80);
      const probe=await lane.request('/cdn-cgi/trace');
      const ip=/^ip=([a-fA-F0-9.:]+)$/m.exec(probe.body)?.[1];
      const colo=/^colo=([A-Z]{3})$/m.exec(probe.body)?.[1];
      if(!ip||!colo)error('Не удалось определить узел Cloudflare');
      if(family&&family!==(ip.includes(':')?6:4)){
        error(family===4?'Запрошен IPv4, Cloudflare видит IPv6. Выберите другой канал или «Авто».':
          'Запрошен IPv6, Cloudflare видит IPv4. Выберите другой канал или «Авто».')
      }
      return {ip,colo}
    }
    const {ip,colo}=await trace(lanes[0]);
    if(family&&count>1){
      const probes=await Promise.all(lanes.slice(1).map(trace));
      if(probes.some(p=>p.colo!==colo))error('Во время теста изменился узел Cloudflare')
    }
    const path=await (await post('path')).json();
    if(!path.ok||path.route!==route||(count>1&&path.streams!==count))error('Mihomo не подтвердил канал теста');
    update({ip,colo,hops:path.chains,phase:'ping'});
    const check=r=>{
      const observed=r.headers.get('cf-meta-colo')||r.headers.get('cf-ray')?.split('-').pop();
      if(observed&&observed!==colo)error('Во время теста изменился узел Cloudflare')
    };
    const times=[];
    for(let i=0;i<(calibrate?4:6);i++){
      if(pace)await pace(80);
      const r=await request('/__down?bytes=0');check(r);
      if(i)times.push(r.ms)
    }
    const ping=times.slice().sort((a,b)=>a-b)[Math.floor(times.length/2)];
    if(calibrate)return ping;
    const jitter=times.slice(1).reduce((sum,t,i)=>sum+Math.abs(t-times[i]),0)/(times.length-1);
    update({ping,jitter});
    // Start the channel clock after the unloaded latency samples. A group
    // of concurrent requests has one elapsed time, not one per connection.
    clearTimeout(clock);
    const startTime=performance.now(),duration=limits.seconds*1000;
    if(duration)clock=setTimeout(expire,duration);
    for(const phase of ['down','up']){
      const up=phase==='up',limit=limits.mib?limits.mib*MiB*(up?2:3)/5:Infinity;
      const start=performance.now();
      const end=duration?Math.min(startTime+duration,start+duration/2):Infinity;
      let total=0,last=start;
      const inflight=Array(count).fill(0);
      update({phase,rate:0});
      const report=()=>{
        const bytes=inflight.reduce((sum,n)=>sum+n,total);
        update({phase,rate:bytes*8/Math.max(performance.now()-start,1)/1000})
      };
      async function transfer(lane,index){
        // At high concurrency the old 64 KiB start produced several waves
        // of small requests within one RTT. Give short runs smaller blocks.
        let leftBytes=limit/count,previousTime=0;
        let n=pace?(duration===5000?MiB/4:duration===10000?MiB/2:MiB):65536;
        while(leftBytes>0){
          signal.throwIfAborted();
          if(pace){
            try{await pace(up?50:80)}
            catch(e){if(expired&&!signal.aborted&&e.name==='AbortError')break;throw e}
          }
          const left=end-performance.now();
          if(left<=0||previousTime&&left<Math.max(ping*1.35,previousTime*0.45,45))break;
          // Avoid another request just for a small tail of a fixed budget.
          const cap=(up?2:8)*MiB;
          if(pace&&leftBytes<=cap&&leftBytes<=n*1.5)n=leftBytes;
          n=Math.min(n,leftBytes);
          let r;
          try{
            r=await lane.request('/__'+phase+'?bytes='+n,up?new Uint8Array(n):null,
              up?null:bytes=>{inflight[index]=bytes;report()})
          }catch(e){
            if(expired&&!signal.aborted&&e.name==='AbortError')break;
            throw e
          }
          check(r);
          if(!up&&r.received!==n)error('Неполный ответ Cloudflare');
          inflight[index]=0;
          total+=n;leftBytes-=n;last=performance.now();previousTime=r.ms;
          update({[phase+'Bytes']:total});
          report();
          const nextMs=Math.min(1200,(end-performance.now())*0.65);
          n=Math.min(cap,Math.max(16384,Math.round(n*nextMs/Math.max(1,r.ms))),n*8)
        }
      }
      await Promise.all(lanes.map(transfer));
      signal.throwIfAborted();
      if(!total||last<=start)error('Превышено время измерения');
      update({[phase]:total*8/(last-start)/1000})
    }
    update({phase:'done'})
  }catch(e){
    if(signal.aborted)throw e;
    if(expired)error('Превышено время измерения');
    throw e
  }finally{
    clearTimeout(clock);
    signal.removeEventListener('abort',cancel);
    cancel();
    await Promise.all([closing,reader?.cancel().catch(()=>{})])
  }
}
window.clientSpeedTest=one;
})();
