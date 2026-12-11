from ui_i18n import text as _ui
from durable_io import replace as durable_replace
from pathlib import Path
from dataclasses import dataclass
#!/usr/bin/env python3
import base64, ipaddress, json, os, re, socket, tempfile, urllib.parse, urllib.request, subprocess, shutil, time
from functools import lru_cache
B='/etc/mihomo/rules'; DB=B+'/managed-proxies.json'; PF=B+'/user-proxies.yaml'; API='http://127.0.0.1:9090'; TEST='https://www.gstatic.com/generate_204'
def read():
 if not os.path.exists(DB): return {'nodes':[]}
 with open(DB,encoding='utf-8') as stream: d=json.load(stream)
 if not isinstance(d.get('nodes'),list): raise ValueError('Invalid proxy database')
 return d
def put(path,obj):
 if path==DB:
  from profile_scenario_store import compact
  obj=compact(obj,Path(path).parent)
 fd,t=tempfile.mkstemp(prefix='.proxy-',dir=B)
 try:
  with os.fdopen(fd,'w',encoding='utf-8') as f: json.dump(obj,f,ensure_ascii=False,indent=2); f.write('\n'); f.flush(); os.fsync(f.fileno())
  durable_replace(t,path)
 finally:
  if os.path.exists(t): os.unlink(t)
def save(d):
 put(DB,d); put(PF,{'proxies':[x['proxy'] for x in d['nodes']]})
@lru_cache(maxsize=2)
def _reality_client_version(binary_signature):
 try:
  result=subprocess.run(['/mihomo','-v'],capture_output=True,text=True,timeout=20)
  if result.returncode==0 and 'uvpnc-reality-version' in result.stdout:
   return '26.11.9'
 except OSError:pass
 return None
def reality_client_version():
 try:
  stat=os.stat('/mihomo')
 except OSError:return None
 try:return _reality_client_version((stat.st_mtime_ns,stat.st_size))
 except subprocess.TimeoutExpired:return None
def fetch(url):
 u=urllib.parse.urlsplit(url)
 if u.scheme!='https' or not u.hostname or u.username or u.password: raise ValueError('Only credential-free HTTPS sources are accepted')
 for x in socket.getaddrinfo(u.hostname,u.port or 443,type=socket.SOCK_STREAM):
  if not ipaddress.ip_address(x[4][0]).is_global: raise ValueError('Source resolves to a non-public IP')
 req=urllib.request.Request(url,headers={'User-Agent':'Mihomo-Control/1.0'})
 with urllib.request.urlopen(req,timeout=15) as r:
  if urllib.parse.urlsplit(r.geturl()).hostname!=u.hostname or not r.geturl().startswith('https://'): raise ValueError('Unsafe redirect refused')
  b=r.read(2*1024*1024+1)
 if len(b)>2*1024*1024: raise ValueError('Source exceeds 2 MiB')
 s=b.decode('utf-8-sig','replace').strip()
 if 'vless://' not in s:
  try:s=base64.b64decode(s+'='*(-len(s)%4)).decode('utf-8','replace')
  except Exception:pass
 return s
def parse_uri(u,used):
 from vpn_import import (TLS_OPTIONS, TRANSPORT_OPTIONS, apply_tls_options, apply_transport,
                         options_of, require_options, uri_boolean)
 p=urllib.parse.urlsplit(u); q=options_of(p)
 if p.scheme!='vless' or not p.hostname or not p.port: raise ValueError('Invalid VLESS URI')
 uid=urllib.parse.unquote(p.username or '')
 if not re.fullmatch(r'[0-9a-fA-F-]{32,36}',uid): raise ValueError('Invalid VLESS UUID')
 nm=re.sub(r'[^A-Za-z0-9_.-]+','-',urllib.parse.unquote(p.fragment)).strip('-.') or p.hostname
 nm=nm[:55]; base=nm; k=2
 while nm in used: nm=f'{base}-{k}'; k+=1
 x={'name':nm,'type':'vless','server':p.hostname,'port':p.port,'uuid':uid,'udp':True}
 compat = 'support-x25519mlkem768'
 require_options(q, TLS_OPTIONS | TRANSPORT_OPTIONS |
                 {'security', 'flow', 'encryption', 'pbk', 'sid', 'spx', 'packetEncoding', compat})
 if q.get('flow'):x['flow']=q['flow']
 sec=q.get('security','none').lower()
 if sec not in ('none','tls','reality'):raise ValueError('Unsupported VLESS security')
 if sec in ('tls','reality'):
  x['tls']=True
  apply_tls_options(x, q)
 if sec=='reality':
  if not q.get('pbk'):raise ValueError('Missing REALITY public key')
  ro={'public-key':q['pbk']}
  if q.get('sid'):ro['short-id']=q['sid']
  if q.get('spx') and q['spx'] != '/':ro['spider-x']=q['spx']
  if compat in q:
   ro[compat]=uri_boolean(q[compat])
  elif os.environ.get('MIHOMO_REALITY_COMPAT')=='1':
   # Keep the imported fingerprint: fixed Chrome is not reliable for these peers.
   # core-supervisor retries the specific unsupported-curve randomized failure.
   ro[compat]=True
  if client_version:=reality_client_version():ro['client-version']=client_version
  x['reality-opts']=ro
 apply_transport(x, q)
 if q.get('encryption'):x['encryption']=q['encryption']
 if q.get('packetEncoding'):
  if q['packetEncoding'] not in ('xudp','packetaddr'):
   raise ValueError('Unsupported VLESS packet encoding')
  x['packet-encoding']=q['packetEncoding']
 return x
def sync():
 from vpn_clients import LOCK
 from vpn_profile_runtime import reconcile
 with LOCK:
  reconcile(read())
  for p in ('/etc/mihomo/rules/build-service-routes.py','/etc/mihomo/rules/apply-service-routes.py'):
   r=subprocess.run(['python3',p],capture_output=True,text=True,timeout=210)
   if r.returncode:raise RuntimeError((r.stderr or r.stdout)[-1200:])
def import_source(src):
 src=fetch(src.strip()) if src.strip().startswith('https://') else src.strip()
 if 'vless://' not in src:
  try:src=base64.b64decode(src+'='*(-len(src)%4)).decode('utf-8','replace')
  except Exception:pass
 lines=[x.strip() for x in src.splitlines() if x.strip() and not x.lstrip().startswith('#')]
 if not lines or any(not x.startswith('vless://') for x in lines):raise ValueError('Provide VLESS URI lines or an HTTPS link returning a plain/base64 VLESS list')
 if len(lines)>100:raise ValueError('Maximum import size is 100 proxies')
 d=read(); old=json.loads(json.dumps(d)); used={x['proxy']['name'] for x in d['nodes']}; new=[]
 for line in lines:
  x=parse_uri(line,used); used.add(x['name']); new.append({'proxy':x,'balance':False})
 d['nodes']+=new
 try:save(d); sync()
 except Exception:
  save(old)
  try:sync()
  except Exception:pass
  raise
 return [x['proxy']['name'] for x in new]

def import_connections(src,kind='auto',name='VPN',client='mihomo'):
 import vpn_clients
 if client not in vpn_clients.NAMES or not vpn_clients.binary(client):raise ValueError('Выбранный VPN-клиент не установлен')
 from vpn_import import parse,unique
 src=fetch(src.strip()) if src.strip().startswith('https://') and not urllib.parse.urlsplit(src.strip()).username else src
 old=read();new=json.loads(json.dumps(old))
 used={x['proxy']['name'] for x in new['nodes']}|{'DIRECT','REJECT','GLOBAL','SELECTOR','LOADBALANCE','TRANSIT','PASS','COMPATIBLE'}
 nodes=[unique(x,used) for x in parse(src,kind,name)]
 if not nodes or len(nodes)>100:raise ValueError('Можно добавить от 1 до 100 соединений')
 # Validate before writing the managed database, without exposing credentials in errors.
 fd,filename=tempfile.mkstemp(prefix='.vpn-validate-',suffix='.json',dir=B)
 try:
  with os.fdopen(fd,'w') as out:json.dump({'proxies':[x['proxy'] for x in old['nodes']]+nodes,'rules':['MATCH,DIRECT']},out)
  checked=subprocess.run(['mihomo','-t','-d','/etc/mihomo','-f',filename],capture_output=True,text=True,timeout=60)
  if checked.returncode:
   message=(checked.stderr or checked.stdout)[-1200:]
   for node in nodes:
    for key in ('password','uuid','private-key','pre-shared-key','key'):
     if isinstance(node.get(key),str) and node[key]:message=message.replace(node[key],'***')
   raise ValueError('Ядро отклонило конфигурацию: '+message)
 finally:
  if os.path.exists(filename):os.unlink(filename)
 new['nodes'] += [{'proxy':node,'balance':False} for node in nodes]
 snapshots={path:path.read_bytes() if path.exists() else None for path in (vpn_clients.SB,vpn_clients.XR)}
 try:
  save(new);sync()
  if client!='mihomo':
   for node in nodes:vpn_clients.select(node['name'],client)
 except Exception:
  save(old)
  for path,raw in snapshots.items():
   if raw is None:path.unlink(missing_ok=True)
   elif not path.exists() or path.read_bytes()!=raw:vpn_clients.write(path,raw,0o600)
  if client=='sing-box' and snapshots[vpn_clients.SB] is not None:
   try:vpn_clients.reload_sb()
   except Exception:pass
  try:sync()
  except Exception:pass
  raise
 return [x['name'] for x in nodes]
def set_balance(name,on):
 d=read(); old=json.loads(json.dumps(d)); x=next((x for x in d['nodes'] if x['proxy']['name']==name),None)
 if x: x['balance']=bool(on)
 else: d.setdefault('balance_overrides',{})[name]=bool(on)
 try:save(d); sync()
 except Exception:
  save(old)
  try:sync()
  except Exception:pass
  raise

def set_balance_many(names,on=True,*,subscription=None,verify=None):
 names=list(dict.fromkeys(x for x in names if x))
 if not names and subscription is None: raise ValueError("Не выбраны прокси для включения")
 d=read(); old=json.loads(json.dumps(d)); selected=set(names)
 if subscription is not None:
  sub=d.get('subscriptions',{}).get(subscription)
  if sub is None:raise ValueError("Подписка не найдена.")
  if on:sub.pop('balance_paused',None)
  else:sub['balance_paused']=True
 for node in d['nodes']:
  if node['proxy']['name'] in selected: node['balance']=bool(on)
 managed={node['proxy']['name'] for node in d['nodes']}
 overrides=d.setdefault('balance_overrides',{}) if names else {}
 for name in names:
  if name in managed: overrides.pop(name,None)
  else: overrides[name]=bool(on)
 def apply(data):
  if names:
   save(data)
   sync()
  else:
   put(DB,data)
 try:
  apply(d)
  if verify: verify()
 except Exception:
  if names:
   save(old)
   try: sync()
   except Exception: pass
  else: put(DB,old)
  raise
 return len(names)

def remove_yaml_proxy(text,name):
 pat=re.compile(r"(?m)^  - name:\s*[\"']?"+re.escape(name)+r"[\"']?\s*$")
 m=pat.search(text)
 if not m: raise ValueError("Proxy is not present in startup provider: "+name)
 nxt=re.search(r"(?m)^(?:  - name:|YAML\s*$)",text[m.end():])
 end=m.end()+nxt.start() if nxt else len(text)
 return text[:m.start()]+text[end:]

def write_text_atomic(path,text):
 fd,tmp=tempfile.mkstemp(prefix=".proxy-delete-",dir=os.path.dirname(path))
 try:
  with os.fdopen(fd,'w',encoding='utf-8') as f:
   f.write(text); f.flush(); os.fsync(f.fileno())
  durable_replace(tmp,path)
 finally:
  if os.path.exists(tmp): os.unlink(tmp)

def route_transfer(names, destination=None):
    import routing_panel
    from configuration_draft import load
    from profile_requirements import (
        TRANSFERABLE, applied_references, channel_targets, draft_references, read_document, transfer_route,
    )

    targets = channel_targets(names)
    if not targets:
        return [], {}
    root = Path(B)
    draft = load()
    applied = [ref for ref in applied_references(root) if ref.route in targets
               and (ref.enabled or ref.filename != 'scheduler-tasks.json')]
    staged = [ref for ref in draft_references(root, draft) if ref.route in targets]

    def label(ref):
        state = '' if ref.enabled else ' (выключено)'
        return f'{targets[ref.route]} → {ref.label}{state}'

    references = list(dict.fromkeys([*(label(ref) for ref in applied),
                                     *(label(ref) + ' · Черновик' for ref in staged)]))
    if not destination or not references:
        return references, {}
    if staged or draft.get('files') or draft.get('clients') or draft.get('routes'):
        raise ValueError('Перед переносом маршрутов примените или отмените текущий черновик.')
    blocked = [label(ref) for ref in applied if ref.filename not in TRANSFERABLE]
    if blocked:
        raise ValueError('Измените привязки в указанных разделах перед удалением:\n'
                         + '\n'.join(dict.fromkeys(blocked)))

    choices = routing_panel.available_main_routes(routing_panel.global_info())
    if (destination in targets or destination not in choices
            or not (destination == 'LOADBALANCE' or destination.startswith(('CHANNEL-', 'BAL-')))):
        raise ValueError('Выберите доступный маршрут, который останется после удаления.')

    changes = {}
    for ref in applied:
        path = root / ref.filename
        if path not in changes:
            changes[path] = read_document(path, ref.filename)
        transfer_route(changes[path], ref, destination)
    return references, changes

def delete_many(names=(), *, subscription=None, destination=None):
 import vpn_clients
 with vpn_clients.LOCK:
  return _delete_many(names,subscription=subscription,destination=destination)

def _delete_many(names, *, subscription, destination):
 d=read(); old=json.loads(json.dumps(d))
 if subscription is not None:
  if subscription not in d.get('subscriptions',{}):raise ValueError('Подписка не найдена')
  names=[n['proxy']['name'] for n in d['nodes'] if n.get('subscription')==subscription]
  del d['subscriptions'][subscription]
 else:
  names=list(dict.fromkeys(x for x in names if x))
  if not names: raise ValueError("Не выбраны прокси для удаления")
 references,changes=route_transfer(names,destination)
 if references and not destination:
  raise ValueError('Удаление заблокировано. Каналы используются напрямую:\n'
                   +'\n'.join(references)
                   +'\nВыберите маршрут для переноса или измените привязки в указанных разделах.')
 managed_names={x['proxy']['name'] for x in d['nodes']}
 native=[x for x in names if x not in managed_names]
 d['nodes']=[x for x in d['nodes'] if x['proxy']['name'] not in names]
 for name in names: d.setdefault('balance_overrides',{}).pop(name,None)
 startup='/etc/mihomo/user_sh/10-reality.sh'
 active='/etc/mihomo/srv.yaml'
 old_start=Path(startup).read_text(encoding='utf-8') if native else None
 old_active=Path(active).read_text(encoding='utf-8') if native else None
 new_start=old_start; new_active=old_active
 for name in native:
  new_start=remove_yaml_proxy(new_start,name)
  new_active=remove_yaml_proxy(new_active,name)
 stamp=time.strftime('%Y%m%d-%H%M%S')
 if native:
  shutil.copy2(startup,startup+'.bak-proxy-delete-'+stamp)
  shutil.copy2(active,active+'.bak-proxy-delete-'+stamp)
 import vpn_clients
 client_configs={path:path.read_bytes() if path.exists() else None for path in (vpn_clients.SB,vpn_clients.XR)}
 originals={path:path.read_bytes() if path.exists() else None for path in changes}
 router=None;client_snapshot=None
 if Path(B)/'client-settings.json' in changes:
  import client_policy, client_panel, router_routes
  router=router_routes.Router()
  state=client_panel.read_state(router,cache=False)
  client_snapshot=client_policy.owned_snapshot(router)
 try:
  for path,data in changes.items():
   write_text_atomic(path,json.dumps(data,ensure_ascii=False))
  if native:
   write_text_atomic(startup,new_start)
   write_text_atomic(active,new_active)
  save(d)
  if names:
   sync()
   if router is not None:
    client_policy.apply(router,changes[Path(B)/'client-settings.json'],state)
   from vpn_clients import remove_unused
   remove_unused(names)
 except Exception:
  for path,raw in originals.items():
   if raw is None:path.unlink(missing_ok=True)
   else:vpn_clients.write(path,raw,0o600)
  for path,raw in client_configs.items():
   if raw is None:path.unlink(missing_ok=True)
   else:vpn_clients.write(path,raw,0o600)
  if client_configs[vpn_clients.SB] is not None:
   try:vpn_clients.reload_sb()
   except Exception:pass
  if native:
   write_text_atomic(startup,old_start)
   write_text_atomic(active,old_active)
  save(old)
  try: sync()
  except Exception: pass
  if router is not None:
   client_policy.restore(router,client_snapshot)
  raise
 return len(names)

def delete(name, destination=None):
 return delete_many([name],destination=destination)

def delay(name, url=TEST, timeout_ms=5000, expected=None):
 from urllib.parse import quote
 query={'url':url,'timeout':timeout_ms}
 if expected is not None:query['expected']=expected
 path='/providers/proxies/USER-MANAGED/'+quote(name,safe='')+'/healthcheck?'+urllib.parse.urlencode(query)
 with urllib.request.urlopen(API+path,timeout=timeout_ms/1000+3) as r:return json.load(r).get('delay',-1)
def client_endpoints():
 # Resolve local sing-box bridges to display-only remote endpoint metadata.
 # Never copy client credentials into the proxy provider or the HTML.
 try:
  with open('/etc/mihomo/clients/sing-box.json',encoding='utf-8') as source:config=json.load(source)
  outbounds={x.get('tag'):x for x in config.get('outbounds',[]) if isinstance(x,dict)}
  endpoints={}
  for inbound in config.get('inbounds',[]):
   if inbound.get('listen') not in ('127.0.0.1','::1','localhost'):continue
   matches=[r for r in config.get('route',{}).get('rules',[]) if r.get('inbound') in (inbound.get('tag'),[inbound.get('tag')]) and r.get('action','route')=='route']
   if len(matches)!=1:continue
   outbound=outbounds.get(matches[0].get('outbound'),{})
   if outbound.get('server') and outbound.get('server_port'):
    endpoints[str(inbound.get('listen_port'))]={'server':outbound['server'],'port':outbound['server_port'],'type':outbound.get('type','')}
  return endpoints
 except (OSError,ValueError,TypeError,AttributeError):return {}

VPN_GROUP_TABLE_STYLE = '''<style>
.subscription-table [hidden]{display:none!important}
body .proxy-manager-table.subscription-table .vpn-group-heading th{width:auto;background:var(--ui-surface-alt);padding:6px 10px}
.vpn-group-bar{display:grid;grid-template-columns:minmax(0,1fr) auto;align-items:center;gap:10px}
.vpn-group-actions{display:flex;align-items:center;gap:6px;flex-wrap:nowrap}
.vpn-group-actions form{margin:0}
body .proxy-manager .subscription-table .vpn-group-delete button{background:#c62828;border-color:#c62828;color:#fff}
body .proxy-manager .subscription-table .vpn-group-delete button:hover{background:#a91f1f;border-color:#a91f1f}
body .proxy-manager .subscription-table .vpn-group-bar button{width:auto!important;min-height:38px;padding:6px 9px;font-size:14px;white-space:nowrap}
body .proxy-manager .subscription-table .vpn-group-toggle{display:flex;align-items:center;justify-content:flex-start;gap:8px;min-width:0;text-align:left;background:transparent;border-color:transparent}
body .proxy-manager .subscription-table .vpn-group-toggle>span{display:block;min-width:0;overflow:hidden}
.vpn-group-active{color:#64e5a2}
.vpn-group-toggle::before{content:"▸"}.vpn-group-toggle[aria-expanded=true]::before{content:"▾"}
.vpn-group-meta{display:inline;margin-left:6px;color:var(--ui-muted);font-size:14px;font-weight:400}
.vpn-subscription-usage{display:block;margin-top:2px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;color:var(--ui-text);font-size:14px;font-weight:500;line-height:1.3}
</style>'''

@dataclass(frozen=True)
class RenderSnapshot:
 db: dict
 managed: dict
 names: list
 hosts: dict
 bridges: dict
 active_count: int


def render_snapshot():
 db=read()
 managed={node['proxy']['name']:node for node in db['nodes']}
 hosts={}
 # Read only endpoint metadata from the current SRV provider; credentials are not rendered.
 try:
  in_proxies=False; current=None
  with open('/etc/mihomo/srv.yaml',encoding='utf-8') as stream:
   for line in stream:
    if line.strip()=='proxies:': in_proxies=True; continue
    if in_proxies:
     m=re.match(r'^\s*-\s+name:\s*["\']?([^"\'\s]+)',line)
     if m: current=m.group(1); hosts.setdefault(current,{})
     elif current:
      m=re.match(r'^\s+(server|port):\s*["\']?([^"\'\s]+)',line)
      if m: hosts[current][m.group(1)]=m.group(2)
 except Exception: pass
 try:
  with urllib.request.urlopen(API+'/proxies',timeout=5) as response:
   px=json.load(response)['proxies']
  live_names=[name.removeprefix('CHANNEL-') for name in px if name.startswith('CHANNEL-')]
 except Exception: live_names=[]
 names=list(dict.fromkeys([*live_names, *managed]))
 overrides=db.get('balance_overrides',{})
 active_count=sum(bool(overrides.get(name,managed.get(name,{}).get('balance',True))) for name in live_names)
 return RenderSnapshot(db, managed, names, hosts, client_endpoints(), active_count)


def subscription_profiles(db, managed):
 for subscription, sub in db.get('subscriptions', {}).items():
  for profile in sub.get('provider_profiles', []):
   name = profile.get('route')
   node = managed.get(name, {})
   if (node.get('subscription') == subscription and node.get('provider_profile_key')
       and not node.get('stale') and not node.get('replacement_for')):
    yield subscription, name, profile


def _subscription_order(db):
 """Keep the original order of mixed feeds, including explicitly listed pool members."""
 order = {}
 for sid, sub in db.get('subscriptions', {}).items():
  profiles = sub.get('provider_profiles', ())
  if not any(profile.get('standalone') for profile in profiles):
   continue
  for index, profile in enumerate(profiles):
   if route := profile.get('route'):
    order.setdefault((sid, route), index)
   elif profile.get('standalone'):
    for member in profile.get('members', ()):
     order.setdefault((sid, member), index)
 return order


def connection_label(name, node, *, subscription=False, profile=None):
 synthetic = bool(node.get('provider_profile_key'))
 label = (node.get('source_label') or name) if subscription or synthetic else name
 if profile:
  label = profile.get('name') or label
 country = re.match(r'^([\U0001F1E6-\U0001F1FF]{2})\s*(?=\S)', label) if subscription else None
 if country:
  label = label[country.end():]
 if subscription and synthetic:
  label = node.get('provider_scenario', {}).get('name') or label
 return label, country[1] if country else None


def health_labels(names):
 """Resolve health-check IDs to the labels shown in the VPN table."""
 names = set(names) - {'DIRECT'}
 if not names:
  return {}
 try:
  db = read()
 except (OSError, ValueError):
  return {}
 managed = {node['proxy']['name']: node for node in db['nodes'] if node['proxy']['name'] in names}
 profiles = {name: profile for _, name, profile in subscription_profiles(db, managed)}
 return {name: connection_label(name, node, subscription=bool(node.get('subscription')),
                                profile=profiles.get(name))[0]
         for name, node in managed.items()}


def render(navigation="", *, subscription_controls=None, subscription_groups=None, shared_assets=True, snapshot=None):
 import html
 import vpn_editor
 subscriptions=subscription_controls is not None
 bulk_form_id='delete-selected-subscriptions-form' if subscriptions else 'delete-selected-form'
 snapshot=render_snapshot() if snapshot is None else snapshot
 db, managed, names = snapshot.db, snapshot.managed, snapshot.names
 hosts, bridges = snapshot.hosts, snapshot.bridges
 if subscriptions:
  from vpn_subscriptions import connection_details
  balanced_profiles={}
  profile_members={}
  profile_order=_subscription_order(db)
  for sid, profile_name, profile in subscription_profiles(db, managed):
   balanced_profiles[profile_name] = profile
   profile_members.setdefault(sid, set()).update(profile.get('members', []))
 rows=[];dialogs=[]
 grouped_rows={sid:[] for sid in (subscription_groups or {})}
 group_counts={}
 active_groups=set()
 filters={key:{} for key in ('subscription','type','client','status')}
 replacements={(n.get('subscription'),n['replacement_for']) for n in managed.values()
               if n.get('replacement_for') and not n.get('stale')}
 for name in names:
  n=managed.get(name); proxy=n['proxy'] if n else {}
  subscription=n.get('subscription') if n else None
  if n and n.get('replacement_for'):continue
  pending=(subscription,name) in replacements
  legacy=bool(n and subscription and n.get('stale') and not pending)
  if (bool(subscription) and not legacy)!=subscriptions:continue
  balance_profile=balanced_profiles.get(name) if subscriptions else None
  synthetic=bool(n and n.get('provider_profile_key'))
  host=proxy.get('server') or hosts.get(name,{}).get('server','')
  port=proxy.get('port') or hosts.get(name,{}).get('port','')
  remote=bridges.get(str(port),{}) if host in ('127.0.0.1','::1','localhost') and proxy.get('type') in ('socks5','http') else {}
  if remote:host,port=remote['server'],remote['port']
  if ':' in str(host):host='['+str(host)+']'
  enabled=db.get('balance_overrides',{}).get(name,n.get('balance',True) if n else True)
  if subscriptions and enabled:active_groups.add(subscription)
  e=lambda value: html.escape(str(value),quote=True)
  toggle=(_ui('Включено') if enabled else _ui('Отключено'))
  color='#16803c' if enabled else '#c62828'
  delete='<input type="checkbox" form="'+bulk_form_id+'" name="selected" value="'+e(name)+'" data-balance-enabled="'+('1' if enabled else '0')+_ui('" aria-label="Выбрать прокси ')+e(name)+'">'

  type_label=proxy.get('type','')
  if remote:type_label=remote['type']+' · sing-box'
  if proxy.get('amnezia-wg-option'):type_label='AmneziaWG '+str(proxy['amnezia-wg-option'].get('version',''))
  import vpn_clients
  if n and n.get('connection'):
   endpoint=n['connection'];host=endpoint.get('server',host);port=endpoint.get('port',port);type_label=endpoint.get('type',type_label)
  if balance_profile:type_label=balance_profile.get('protocol') or type_label
  row_attrs=''
  if subscriptions:
   sub_name=db.get('subscriptions',{}).get(subscription,{}).get('name') or _ui('Неизвестная подписка')
   engine=vpn_clients.current(n)
   values={'subscription':(subscription,sub_name), 'type':(type_label or '—',type_label or '—'),
           'client':(engine,vpn_clients.NAMES.get(engine,engine)), 'status':('1' if enabled else '0',toggle)}
   for key,(value,label) in values.items():filters[key][value]=label
   row_attrs=''.join(f' data-{key}="{e(value)}"' for key,(value,label) in values.items())
  stale=(_ui(' · Ожидает проверки замены') if pending else
         _ui(' · Исчез из ответа') if legacy else '')
  editor_id=vpn_editor.dialog_id(name) if n and not synthetic else ''
  if editor_id:dialogs.append(vpn_editor.render(n))
  label,flag=connection_label(name,n or {},subscription=subscriptions,profile=balance_profile)
  name_cell=(f'<button type="button" class="vpn-open-editor" data-vpn-editor="{e(editor_id)}" title="{e(name)}">{e(label)}</button>'
             if editor_id else f'<span title="{e(name)}">{e(label)}</span>')
  if subscriptions and synthetic:
   from vpn_provider_scenario_ui import editor_url
   url=editor_url(name)
   toggle_members=''
   if balance_profile and balance_profile.get('members'):
    row_attrs+=f' data-vpn-profile-members="{e(json.dumps(balance_profile["members"],ensure_ascii=False))}"'
    toggle_members=('<button type="button" class="vpn-balanced-profile-toggle" aria-expanded="false"'
                    f' aria-label="{e(_ui("Соединения профиля"))}"></button>')
   name_cell=(f'<div class="vpn-profile-link">{toggle_members}<a href="{e(url)}"'
              f' data-scenario-editor aria-haspopup="dialog" title="{e(name)}">{e(label)}</a></div>')
  country_host=str((n.get('connection') or {}).get('server') or host).strip('[]') if n else str(host).strip('[]')
  if flag:
   code=''.join(chr(ord(letter)-0x1F1E6+ord('A')) for letter in flag)
   country=f'<td class="vpn-country" title="{code}"><span class="vpn-connection-flag" data-vpn-flag="{code}">{flag}</span></td>'
  elif synthetic:
   country='<td class="vpn-country">🌐</td>'
  else:
   country=f'<td class="vpn-country" data-vpn-host="{e(country_host)}" title="{e(_ui("Страна сервера"))}">🌐</td>'
  address=f'{host}:{port}' if port else str(host)
  value='0' if enabled else '1'
  state_label=(_ui('Отключить') if enabled else _ui('Включить')) if subscriptions else toggle
  state_attrs=(f' data-vpn-toggle-action="{e(label)}" title="{e(toggle)}" aria-label="{e(state_label+" "+label)}"'
               if subscriptions else '')
  state=('<form method="post"><input type="hidden" name="action" value="proxy_balance">'
         f'<input type="hidden" name="name" value="{e(name)}">'
         f'<button type="submit" name="enabled" value="{value}" class="vpn-status-button"{state_attrs}'
         f' style="background:{color};color:white;font-weight:700">{state_label}</button></form>')
  health=(f'<button type="button" class="proxy-health-btn proxy-row-health" data-node="{e(name)}" onclick="checkProxyHealth(this)">'
          f'{_ui("Проверить")} <span class="proxy-health-result">—</span></button>')
  traffic=f'<td class="vpn-traffic" data-vpn-traffic="{e(name)}" style="white-space:nowrap">—</td>'
  selection=f'<td class="proxy-select-cell">{delete}</td>'
  if subscriptions:
   is_member=name in profile_members.get(subscription,())
   position=profile_order.get((subscription,name))
   if not is_member or position is not None:
    group_counts[subscription]=group_counts.get(subscription,0)+1
   if is_member:
    row_attrs+=' data-vpn-profile-member'
    if position is not None:row_attrs+=' data-vpn-standalone'
   if synthetic:
    values=balance_profile or {}
    policy=(n.get('provider_profile') or {}).get('policy',{})
    kind='Балансировка' if policy.get('balancer_tag') and len(policy.get('candidate_tags',()))>1 else 'Профиль'
    details=' · '.join([_ui(kind)]+[values[key] for key in ('protocol','transport','security') if values.get(key)])
   else:
    details=' · '.join(connection_details(n))
   name_cell+=f'<small class="vpn-connection-meta">{e(details)}{stale}</small>'
   row=(f'<tr class="vpn-connection-row" hidden{row_attrs}>{selection}{country}'
        f'<td class="vpn-name-cell">{name_cell}</td>{traffic}'
        f'<td class="vpn-connection-check">{health}</td><td class="vpn-connection-state">{state}</td></tr>')
   grouped_rows.setdefault(subscription,[]).append((position,row))
  else:
   rows.append(f'<tr>{selection}{country}<td class="vpn-name-cell">{name_cell}</td>'
               f'<td class="vpn-type" title="{e(type_label)}{stale}">{e(type_label)}{stale}</td>'
               f'<td class="vpn-endpoint" title="{e(address)}">{e(address)}</td>'
               f'<td>{state}</td><td>{health}</td>{traffic}</tr>')
 if subscriptions:
  for sid,connections in grouped_rows.items():
   connections.sort(key=lambda item:item[0] if item[0] is not None else float('inf'))
   escaped=html.escape(sid,quote=True)
   group=(subscription_groups or {}).get(sid)
   title,metadata,refresh,remove,automation=group if group else (_ui('Неизвестная подписка'),'','','','')
   label=html.escape(title)
   active_class=' class="vpn-group-active"' if sid in active_groups else ''
   count=group_counts.get(sid,0)
   filters['subscription'][sid]=title
   rows.append(''.join(('<tbody data-vpn-group="', f'{escaped}', '"><tr class="vpn-group-heading"><th scope="rowgroup" colspan="6"><div class="vpn-group-bar"><button type="button" class="vpn-group-toggle" aria-expanded="false"><span><strong', f'{active_class}', '>', f'{label}', '</strong> <small>(', f'{count}', ')</small>', f'{metadata}', '</span></button><div class="vpn-group-actions">', f'{refresh}', '<button type="button" data-subscription="', f'{escaped}', _ui('" onclick="checkAllProxyRows(this)">Проверка серверов</button>'), f'{remove}', '</div></div>', f'{automation}', '</th></tr>'))
               +''.join(row for _,row in connections)+'</tbody>')
 script = _ui('''<script>
document.addEventListener('DOMContentLoaded',()=>{
 let pending=false;
 const size=n=>{const units=['Б','КБ','МБ','ГБ','ТБ'];let i=0;while(n>=1024&&i<units.length-1){n/=1024;i++;}return n.toLocaleString('ru-RU',{maximumFractionDigits:i?2:0})+' '+units[i];};
 async function traffic(){if(pending)return;pending=true;const cells=document.querySelectorAll('[data-vpn-traffic]');try{
  const response=await fetch('/api/vpn-traffic',{cache:'no-store'});if(!response.ok)throw Error();const data=await response.json();
  for(const cell of cells){const value=data.servers[cell.dataset.vpnTraffic]||{download:0,upload:0};cell.textContent='↓ '+size(value.download)+' / ↑ '+size(value.upload);cell.title=data.status+' · Учёт с '+data.since;}
 }catch(e){for(const cell of cells)cell.title='Нет связи со счётчиками трафика';}finally{pending=false;}}
 document.addEventListener('vpn-rows-updated',traffic);
 traffic();const timer=setInterval(traffic,30000);window.addEventListener('pagehide',()=>clearInterval(timer));
});
const vpnMemberSlots=new WeakMap();
function updateSubscriptionGroups(panel){
 const filters=[...panel.querySelectorAll('[data-vpn-filter]')].filter(filter=>filter.value);
 const subscriptionFilter=filters.find(filter=>filter.dataset.vpnFilter==='subscription');
 const connectionFilters=filters.some(filter=>filter!==subscriptionFilter);
 for(const group of panel.querySelectorAll('[data-vpn-group]')){
  const toggle=group.querySelector('.vpn-group-toggle');
  const expanded=toggle.getAttribute('aria-expanded')==='true';
  const rows=[...group.querySelectorAll('tr[data-subscription]')];
  const activeProfile=group.querySelector('.vpn-balanced-profile-toggle[aria-expanded="true"]')?.closest('tr');
  for(const row of rows){
   const home=vpnMemberSlots.get(row);
   if(home && home.profile!==activeProfile){
    home.slot.replaceWith(row);
    vpnMemberSlots.delete(row);
   }
  }
  const selections=new Map(rows.map(row=>[row.querySelector('input[name="selected"]'),row]));
  const byName=new Map([...selections].map(([checkbox,row])=>[checkbox.value,row]));
  const openMembers=new Set();
  if(activeProfile){
   let anchor=activeProfile;
   for(const name of JSON.parse(activeProfile.dataset.vpnProfileMembers)){
    const row=byName.get(name);
    if(!row?.hasAttribute('data-vpn-profile-member'))continue;
    openMembers.add(row);
    if(anchor.nextElementSibling!==row){
     // Keep a place for a standalone server while its one interactive row is inside a pool.
     if(row.hasAttribute('data-vpn-standalone') && !vpnMemberSlots.has(row)){
      const slot=document.createComment('vpn-server');
      row.before(slot);
      vpnMemberSlots.set(row,{slot,profile:activeProfile});
     }
     anchor.after(row);
    }
    anchor=row;
   }
  }
  let matching=0;
  for(const [checkbox,row] of selections){
   row.dataset.status=checkbox.dataset.balanceEnabled;
   const matches=filters.every(filter=>filter.value===row.dataset[filter.dataset.vpnFilter]);
   if(matches)matching++;
   const openMember=openMembers.has(row);
   row.classList.toggle('vpn-profile-member-open',openMember);
   const nested=row.hasAttribute('data-vpn-profile-member') && !row.hasAttribute('data-vpn-standalone');
   row.hidden=!expanded || !matches || (nested && !openMember && !connectionFilters);
   if(row.hidden)checkbox.checked=false;
  }
  group.hidden=(subscriptionFilter && subscriptionFilter.value!==group.dataset.vpnGroup)
   || (connectionFilters && matching===0);
 }
}
document.addEventListener('DOMContentLoaded',()=>{
 const panel=document.querySelector('.subscription-table')?.closest('.proxy-manager');
 if(panel)updateSubscriptionGroups(panel);
});
document.addEventListener('change',event=>{
 if(!event.target.matches('[data-vpn-filter]'))return;
 const panel=event.target.closest('.proxy-manager');
 if(event.target.value){
  for(const toggle of panel.querySelectorAll('.vpn-group-toggle'))toggle.setAttribute('aria-expanded','true');
 }
 updateSubscriptionGroups(panel);
});
document.addEventListener('click',event=>{
 const row=event.target.closest('tr[data-vpn-profile-members]');
 const control=event.target.closest('a,button,input,select,textarea,label,summary,[role="button"],[contenteditable]');
 const profile=control?.matches('.vpn-balanced-profile-toggle') ? control :
  (!control && !event.defaultPrevented && row?.querySelector('.vpn-balanced-profile-toggle'));
 if(profile){
  const group=profile.closest('[data-vpn-group]');
  const open=profile.getAttribute('aria-expanded')==='true';
  group.querySelector('.vpn-balanced-profile-toggle[aria-expanded="true"]')?.setAttribute('aria-expanded','false');
  profile.setAttribute('aria-expanded',String(!open));
  updateSubscriptionGroups(group.closest('.proxy-manager'));
  return;
 }
 const toggle=event.target.closest('[data-vpn-group] .vpn-group-toggle');
 if(!toggle)return;
 toggle.setAttribute('aria-expanded',String(toggle.getAttribute('aria-expanded')!=='true'));
 updateSubscriptionGroups(toggle.closest('.proxy-manager'));
});
function enableSelectedProxies(button) {
 const form=button.closest('.proxy-manager').querySelector('[data-vpn-bulk]');
 if(![...form.elements].some(field=>field.name==='selected'&&field.checked))return;
 form.querySelector('input[name="action"]').value="proxy_enable_selected";
 form.requestSubmit();
 form.querySelector('input[name="action"]').value="proxy_delete_selected";
}
function selectInactiveProxies(button) {
 const boxes=button.closest('.proxy-manager').querySelectorAll('input[name="selected"]');
 for(const box of boxes) box.checked=!box.closest("tr").hidden && box.dataset.balanceEnabled==="0";
}
async function checkAllProxyRows(button, selectAvailable=false) {
 const label=button.textContent;
 const rows=Array.from(button.closest('.proxy-manager').querySelectorAll(".proxy-row-health")).filter(row=>{
  const tr=row.closest('tr');
  return button.dataset.subscription ? tr.dataset.subscription===button.dataset.subscription : !tr.hidden;
 });
 let next=0,done=0;
 button.disabled=true;
 button.textContent="Проверено 0 из "+rows.length;
 async function worker() {
  while(true) {
   const index=next++;
   if(index>=rows.length)return;
   await checkProxyHealth(rows[index]);
   done++;
   button.textContent="Проверено "+done+" из "+rows.length;
  }
 }
 await Promise.all(Array.from({length:Math.min(30,rows.length)},worker));
 if(selectAvailable) {
  for(const row of rows) {
   const value=Number.parseInt(row.querySelector(".proxy-health-result")?.textContent,10);
   const box=row.closest("tr")?.querySelector('input[name="selected"]');
   if(box) box.checked=!box.closest("tr").hidden && Number.isFinite(value) && value>0;
  }
 }
 if(selectAvailable) button.innerHTML="Проверить все и выбрать<br>доступные";
 else button.textContent=label;
 button.disabled=false;
}
</script>''') if shared_assets else ''
 result = script + '<section class="routing-panel proxy-manager">' + navigation + _ui('<details class="proxy-import-spoiler"><summary>Добавить прокси</summary><form method="post" class="proxy-import-form"><input type="hidden" name="action" value="proxy_import"><div class="proxy-import-box"><textarea name="source" rows="8" wrap="off" placeholder="vless://… либо HTTPS-ссылка на список VLESS URI" required></textarea><div class="proxy-import-footer"><button type="submit">Импортировать и применить</button></div></div></form></details><div class="proxy-check-select-toolbar"><button type="button" onclick="checkAllProxyRows(this,true)">Проверить все и выбрать<br>доступные</button><button type="button" onclick="enableSelectedProxies(this)">Включить<br>выбранные</button><button type="button" onclick="selectInactiveProxies(this)">Выбрать<br>неактивные</button><form id="')+bulk_form_id+_ui('" data-vpn-bulk method="post"><input type="hidden" name="action" value="proxy_delete_selected"><button type="submit">Удалить<br>выбранные</button></form></div><div class="proxy-table-wrap"><table class="proxy-manager-table"><thead><tr><th class="proxy-select-cell"><span class="proxy-visually-hidden">Выбор</span></th><th>Прокси</th><th>Сервер</th><th>Статус</th><th><button type="button" id="check-all-proxies" onclick="checkAllProxyRows(this)">Проверить все</button></th></tr></thead><tbody>')+''.join(rows)+'</tbody></table></div></section><style>.proxy-import-spoiler>summary{cursor:pointer;display:flex;align-items:center;gap:9px;list-style:none;font-size:18px;font-weight:700}.proxy-import-spoiler>summary::-webkit-details-marker{display:none}.proxy-import-spoiler>summary::before{content:"";width:0;height:0;border-top:5px solid transparent;border-bottom:5px solid transparent;border-left:7px solid currentColor;flex:none}.proxy-import-spoiler[open]>summary{margin-bottom:14px}.proxy-import-spoiler[open]>summary::before{transform:rotate(90deg)}.proxy-import-box{width:100%;box-sizing:border-box;border:1px solid #b8c2d3;border-radius:8px;overflow:hidden}.proxy-import-box textarea{display:block;width:100%;height:10em;min-height:10em;max-height:10em;box-sizing:border-box;resize:none;overflow:auto;white-space:pre;border:0!important;border-radius:0!important}.proxy-import-footer{display:flex;justify-content:flex-end;padding:8px 10px;border-top:1px solid #b8c2d3}.proxy-table-wrap{width:100%;box-sizing:border-box;margin-top:16px;padding:8px;border:1px solid #b8c2d3;border-radius:10px;overflow-x:auto}.proxy-check-select-toolbar{display:flex;align-items:stretch;justify-content:flex-start;gap:8px;margin:16px 0 0}.proxy-check-select-toolbar button{min-height:52px;height:auto;box-sizing:border-box;padding:8px 12px;line-height:1.2;text-align:center;white-space:normal}.proxy-manager-table{width:100%;min-width:100%;table-layout:auto;margin:0;border-collapse:collapse;text-align:left}.proxy-manager-table th,.proxy-manager-table td{text-align:left!important;vertical-align:middle;padding:10px 12px;border-bottom:1px solid #d8deea}.proxy-manager-table thead th{white-space:nowrap}.proxy-manager-table thead th:last-child{white-space:normal}.proxy-bulk-actions{display:flex;align-items:center;justify-content:center;gap:8px;white-space:normal}.proxy-bulk-actions form{margin:0}.proxy-bulk-actions button{min-height:38px;white-space:normal;line-height:1.15}.proxy-manager-table tbody tr:last-child td{border-bottom:0}.proxy-manager-table th:last-child,.proxy-manager-table td:last-child{text-align:left!important}.proxy-manager-table th:last-child{min-width:150px}body .proxy-check-select-toolbar{flex-wrap:wrap;align-items:stretch}body .proxy-check-select-toolbar form{display:flex;margin:0;align-items:stretch}body .routing-panel .proxy-check-select-toolbar button{display:block;min-height:56px;height:auto;margin:0;padding:8px 14px;border:1px solid #315ee8;border-radius:8px;background:#315ee8;color:#fff;font:inherit;font-weight:700;line-height:1.25;text-align:center;white-space:normal;box-sizing:border-box}body .routing-panel .proxy-check-select-toolbar button:disabled{opacity:.55;cursor:wait}body .routing-panel .proxy-check-select-toolbar button:not(:disabled):hover{background:#244dcc;border-color:#244dcc}.proxy-manager-table .proxy-select-cell{width:44px;text-align:center!important}.proxy-select-cell input[type="checkbox"]{width:18px;height:18px;min-width:18px;padding:0;margin:0;vertical-align:middle;accent-color:#315ee8}.proxy-visually-hidden{position:absolute;width:1px;height:1px;padding:0;margin:-1px;overflow:hidden;clip:rect(0,0,0,0);white-space:nowrap;border:0}</style>'

 result=result.replace(_ui('<th>Прокси</th>'),_ui('<th>Страна</th><th>VPN</th><th>Тип</th>'),1)
 result+=''.join(dialogs)
 if shared_assets:
  result+=vpn_editor.assets()
 from vpn_import import form
 result=result.replace('</tr></thead>',_ui('<th title="Принято / отправлено через этот VPN">Трафик ↓ / ↑</th></tr></thead>'))
 result+=_ui('<p class="vpn-traffic-note">Суммарный объём: ↓ принято / ↑ отправлено. Обновление раз в 30 секунд. Счётчики сохраняются между перезапусками. Учёт приблизительный: короткие соединения между опросами могут не учитываться.</p>')
 if subscriptions:
  labels={'subscription':_ui('Подписка'),'type':_ui('Тип соединения'),'client':_ui('Клиент'),'status':_ui('Статус')}
  controls=[]
  for key,label in labels.items():
   options=''.join(f'<option value="{html.escape(value,quote=True)}">{html.escape(text)}</option>'
                   for value,text in sorted(filters[key].items(),key=lambda item:item[1].casefold()))
   controls.append(''.join(('<label>', f'{label}', '<select data-vpn-filter="', f'{key}', _ui('"><option value="">Все</option>'), f'{options}', '</select></label>')))
  filters_html='<div class="vpn-subscription-filters">'+''.join(controls)+'</div>'
  result=re.sub(r'<details class="proxy-import-spoiler">.*?</details>',
                lambda match:subscription_controls+filters_html,result,count=1,flags=re.S)
  result=re.sub(r'<thead>.*?</thead>', '', result, count=1)
  result=result.replace('<tbody>'+''.join(rows)+'</tbody>', ''.join(rows),1)
  result=result.replace('class="proxy-manager-table">','class="proxy-manager-table subscription-table vpn-connections-compact">'
    '<colgroup><col style="width:5%"><col style="width:5%"><col style="width:42%">'
    '<col style="width:18%"><col style="width:16%"><col style="width:14%"></colgroup>',1)
  result+='''<style>.vpn-subscription-add{margin-bottom:16px}
.vpn-subscription-filters{display:grid;grid-template-columns:repeat(4,minmax(0,1fr));gap:10px}
.vpn-subscription-filters label{display:grid;gap:4px;min-width:0;font-size:13px;color:var(--ui-muted)}
body .proxy-manager .vpn-subscription-filters select{width:100%;min-width:0;box-sizing:border-box}
.subscription-table tr[data-vpn-profile-members]{cursor:pointer}
</style>'''+ VPN_GROUP_TABLE_STYLE + '''<style>
@media(max-width:850px){.vpn-subscription-filters{grid-template-columns:repeat(2,minmax(0,1fr))}}
@media(max-width:600px){body .subscription-table tbody tr.vpn-group-heading,body .subscription-table .vpn-group-heading th{display:block}}

</style>'''
 else:
  result=re.sub(r'<details class="proxy-import-spoiler">.*?</details>',lambda match:form(),result,count=1,flags=re.S)
  result=result.replace('class="proxy-manager-table">','class="proxy-manager-table"><colgroup><col style="width:4%"><col style="width:5%"><col style="width:19%"><col style="width:6%"><col style="width:15%"><col style="width:12%"><col style="width:17%"><col style="width:22%"></colgroup>',1)
 result+=_ui('<style>.vpn-client-form{display:flex;flex-direction:column;gap:7px;min-width:130px}.vpn-client-form select{width:145px;padding:8px;border-radius:7px;background:#202a3b;color:inherit;border:1px solid #526078}.vpn-client-form button{min-height:34px;padding:6px 10px}</style><p>Откройте соединение по названию, чтобы изменить его параметры или выбрать клиент. Доступность проверьте кнопкой «Проверить».</p>')
 return result.replace(_ui('Выбрать прокси '),_ui('Выбрать VPN '))
