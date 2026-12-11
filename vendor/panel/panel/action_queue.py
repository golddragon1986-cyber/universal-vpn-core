import json
import os
import sqlite3
from contextlib import contextmanager
from urllib.parse import parse_qs
from panel_events import CHANGES
from runtime_actions import ACTIONS as RUNTIME_ACTIONS
import threading
import time

CATALOG_CHECK_LABEL = "Проверка версий компонентов"

LABELS = {
 "client_apply":"Сохранение клиентов в черновик",
 "panel_update_install":"Обновление панели из GitHub",
 "dns_flush":"Очистка DNS Cache", "core_restart":"Перезапуск VPN-ядер",
 "configuration_apply":"Применение конфигурации",
 "subscription_add":"Добавление VPN-подписки",
 "subscription_refresh":"Обновление VPN-подписки",
 "subscription_edit":"Настройки VPN-подписки",
 "subscription_scenario_save":"Сохранение сценария подписки",
 "subscription_scenario_json_save":"Сохранение сценария подписки",
 "scenario_json_save":"Сохранение сценария",
 "subscription_info_refresh":"Обновление данных VPN-подписки",
 "subscription_delete":"Удаление VPN-подписки",
 "subscription_automation":"Настройки автобалансировки подписки",
 "balancer_change":"Настройки балансировщиков",
 "balancer_strategy":"Настройки балансировщиков",
 "profile_pool_settings":"Настройки отбора серверов",
 "vpn_client":"Выбор VPN-клиента",
 "vpn_edit":"Редактирование VPN-соединения",
 "route_apply":"Применение набора маршрутов", "route_metric":"Метрика маршрута", "route_toggle":"Включение/отключение маршрута", "route_target":"Изменение маршрута сети", "route_add":"Добавление маршрута RouterOS", "route_delete":"Удаление маршрута RouterOS",
 "vpn_import":"Добавление VPN-соединений", "component_change":"Компоненты",
 "proxy_import":"Добавление прокси", "proxy_delete_selected":"Удаление выбранных прокси",
 "proxy_enable_selected":"Включение выбранных прокси", "proxy_balance":"Статус прокси",
 "proxy_delete":"Удаление прокси", "routing_save":"Основной маршрут и правила",
 "service_save":"Сохранение правила", "service_toggle":"Статус правила",
 "service_set_target":"Смена группы правила",
 "service_move":"Порядок правил",
 "service_reorder":"Применение порядка правил",
 "service_delete":"Удаление правила", "service_catalog_import":"Загрузка правил",
 "service_geodata_import":"Создание правила из GeoDAT",
 "quick_scenario":"Подготовка сценария маршрутизации",
 "scenario_create":"Создание сценария",
 "scenario_clone":"Клонирование сценария",
 "scenario_failover_save":"Сохранение автопереключения",
 "scenario_failover_json_save":"Сохранение автопереключения",
 "scenario_failover_delete":"Удаление автопереключения",
 "scenario_delete":"Удаление сценария",
 "scenario_save":"Настройки сценария", "scenario_dns_save":"DNS сценария",
 "scenario_dns_reset":"Общие DNS для сценария",
 "service_refresh_geodata":"Обновление правила GeoDAT",
 "service_update_source":"Обновление правила", "filter_save":"Фильтры загрузки доменов",
 "geodata_source_download":"Скачивание источника GeoDAT",
 "clear_auto_domains":"Очистка списка доменов", "refresh":"Обновление доменов",
 "add":"Добавление доменов", "enable":"Включение домена",
 "domain_dns":"DNS локального домена",
 "dns_save":"Настройки DNS-сервера",
 "disable":"Отключение домена", "delete":"Удаление домена", "restore":"Восстановление копии",
}

def component_name(payload):
 if payload.get('path') != '/action':return ''
 data=parse_qs(payload.get('body',''))
 if data.get('action',[''])[0] != 'component_change':return ''
 return data.get('component',[''])[0]

class ActionQueue:
 def __init__(self,path,execute,start=True,describe=None,recovery=None):
  self.path=path;self.execute=execute;self.describe=describe;self.recovery=recovery;self.wake=threading.Event();self.stop=threading.Event();self.mutation_lock=threading.Lock()
  fd=os.open(path,os.O_CREAT|os.O_RDWR,0o600);os.close(fd);os.chmod(path,0o600)
  with self.db() as db:
   db.execute("CREATE TABLE IF NOT EXISTS jobs (id INTEGER PRIMARY KEY AUTOINCREMENT,label TEXT NOT NULL,payload TEXT,status TEXT NOT NULL,message TEXT NOT NULL DEFAULT '',created REAL NOT NULL,updated REAL NOT NULL)")
   columns={r["name"] for r in db.execute("PRAGMA table_info(jobs)")}
   for name,kind in (("started","REAL"),("finished","REAL"),("duration","REAL"),("subject","TEXT"),("change_text","TEXT")):
    if name not in columns:db.execute("ALTER TABLE jobs ADD COLUMN "+name+" "+kind)
   now=time.time()
   db.execute("UPDATE jobs SET status='failed',payload=NULL,message=?,updated=?,finished=?,duration=CASE WHEN started IS NOT NULL THEN ?-started ELSE NULL END WHERE status='running'",
    ("Выполнение прервано перезапуском панели. Проверьте состояние и повторите действие при необходимости.",now,now,now))
  self.worker=None;self.live_lock=threading.Lock();self.live_messages={};self.cancelled_scenarios=set()
  if start:self.start()
 @contextmanager
 def db(self):
  db=sqlite3.connect(self.path,timeout=10)
  try:
   db.row_factory=sqlite3.Row
   db.execute("PRAGMA synchronous=EXTRA")
   with db:
    yield db
  finally:
   db.close()
 def start(self):
  self.worker=threading.Thread(target=self.run,name="configuration-queue",daemon=True);self.worker.start()
 def active_components(self,db):
  rows=db.execute("SELECT payload FROM jobs WHERE label=? AND status IN ('queued','running')",(LABELS['component_change'],))
  return sorted({name for row in rows if (name:=component_name(json.loads(row['payload'])))})
 def submit(self,label,payload):
  with self.db() as db:
   db.execute("BEGIN IMMEDIATE")
   if label==LABELS['component_change'] and component_name(payload) in self.active_components(db):
    raise ValueError('Для этого компонента уже есть действие в очереди')
   action=parse_qs(payload.get("body","")).get("action",[""])[0]
   if action in RUNTIME_ACTIONS and db.execute("SELECT 1 FROM jobs WHERE label=? AND status IN ('queued','running')",(label,)).fetchone():
    raise ValueError("Эта служебная команда уже выполняется или ожидает в очереди")
   count=db.execute("SELECT count(*) FROM jobs WHERE status IN ('queued','running')").fetchone()[0]
   if count>=200:raise ValueError("Очередь заполнена. Дождитесь выполнения нескольких действий.")
   now=time.time()
   job=db.execute("INSERT INTO jobs(label,payload,status,created,updated) VALUES (?,?,'queued',?,?)",(label,json.dumps(payload,ensure_ascii=False),now,now)).lastrowid
  CHANGES.publish("queue")
  self.wake.set();return job
 def catalog_check(self):
  with self.db() as db:
   row=db.execute("SELECT id,status,message FROM jobs WHERE label=? ORDER BY id DESC LIMIT 1",(CATALOG_CHECK_LABEL,)).fetchone()
  return dict(row) if row else None
 def submit_catalog_check(self):
  with self.db() as db:
   db.execute("BEGIN IMMEDIATE")
   running=db.execute("SELECT id FROM jobs WHERE label=? AND status='running'",(CATALOG_CHECK_LABEL,)).fetchone()
   if running:return running["id"]
   started=time.time()
   job=db.execute("INSERT INTO jobs(label,payload,status,created,updated,started) VALUES (?,NULL,'running',?,?,?)",
                  (CATALOG_CHECK_LABEL,started,started,started)).lastrowid
  def finish(state,message,duration):
   finished=time.time()
   with self.db() as db:
    db.execute("UPDATE jobs SET status=?,message=?,updated=?,finished=?,duration=? WHERE id=?",
               (state,message,finished,finished,duration,job))
   CHANGES.publish("queue")
  def check():
   clock=time.monotonic()
   try:
    from component_versions import catalog
    data=catalog(refresh=True)
    state="done"
    message="Каталоги версий проверены."
    if data["errors"]:message+=" Есть ошибки каталогов."
   except Exception as error:
    state="failed";message=str(error) or "Не удалось проверить версии"
   finish(state,message,time.monotonic()-clock)
  CHANGES.publish("queue")
  try:
   threading.Thread(target=check,name="component-catalog",daemon=True).start()
  except RuntimeError:
   finish("failed","Не удалось начать проверку версий.",0)
   raise
  return job
 def cancel_scenario(self,job_id):
  with self.db() as db:
   db.execute("BEGIN IMMEDIATE")
   row=db.execute("SELECT status FROM jobs WHERE id=? AND label=?", (job_id,LABELS["quick_scenario"])).fetchone()
   if row is None:raise ValueError("Задание подготовки сценария не найдено")
   if row["status"]=="queued":
    now=time.time()
    db.execute("UPDATE jobs SET status='failed',payload=NULL,message=?,updated=?,finished=? WHERE id=?",
               ("Подготовка сценария отменена",now,now,job_id))
   elif row["status"]=="running":
    with self.live_lock:self.cancelled_scenarios.add(job_id)
  CHANGES.publish("queue")
 def history(self,before=0,limit=50):
  fields="id,label,status,message,created,updated,started,finished,duration,subject,change_text"
  limit=max(1,min(100,int(limit)))
  with self.db() as db:
   if before:rows=db.execute("SELECT "+fields+" FROM jobs WHERE id<? ORDER BY id DESC LIMIT ?",(int(before),limit)).fetchall()
   else:rows=db.execute("SELECT "+fields+" FROM jobs ORDER BY id DESC LIMIT ?",(limit,)).fetchall()
   total=db.execute("SELECT count(*) FROM jobs").fetchone()[0]
  jobs=[dict(r) for r in rows]
  with self.live_lock:
   for job in jobs:
    live=self.live_messages.get(job["id"])
    if live:job["message"],job["updated"]=live
  return {"jobs":jobs,"total":total}
 def status(self):
  with self.db() as db:
   counts={r["status"]:r["n"] for r in db.execute("SELECT status,count(*) n FROM jobs WHERE label<>? GROUP BY status",(CATALOG_CHECK_LABEL,))}
   components=self.active_components(db)
  history=self.history(limit=30)
  return dict(history,queued=counts.get("queued",0),running=counts.get("running",0),active_components=components,catalog_check=self.catalog_check())
 def run(self):
  while not self.stop.is_set():
   with self.db() as db:
    db.execute("BEGIN IMMEDIATE")
    row=db.execute("SELECT * FROM jobs WHERE status='queued' ORDER BY id LIMIT 1").fetchone()
    started=time.time()
    if row:db.execute("UPDATE jobs SET status='running',started=?,updated=? WHERE id=?",(started,started,row["id"]))
   if not row:self.wake.wait(.5);self.wake.clear();continue
   CHANGES.publish("queue")
   with self.mutation_lock:self.run_job(row)
 def run_job(self,row):
  clock=time.monotonic();subject=row["label"];change="";after_commit=[]
  recovery_started=False
  recovery_times=[]
  try:
   payload=json.loads(row["payload"])
   action=parse_qs(payload.get("body","")).get("action",[""])[0]
   # Scenario failover saves already journal their own joint file commit.
   transactional=action not in RUNTIME_ACTIONS and action not in {"geodata_source_download","scenario_failover_save"}
   subscription_refresh=(action=="subscription_refresh"
                         or payload.get("subscription_automation",{}).get("operation")=="refresh")
   task_scenario=action=="task_switch_scenario" and payload.get("task_switch_scenario") is True
   def begin_recovery():
    nonlocal recovery_started
    if not self.recovery or recovery_started:return
    recovery_started=True
    start=time.monotonic()
    self.recovery.begin(row["id"],payload)
    recovery_times.append(f"снимок для отката {time.monotonic()-start:.2f} с")
   if transactional and not (subscription_refresh or task_scenario):begin_recovery()
   if self.describe:
    try:subject,change=self.describe(payload)
    except Exception:subject=row["label"];change="Применение настроек"
   with self.db() as db:db.execute("UPDATE jobs SET subject=?,change_text=? WHERE id=?",(subject,change,row["id"]))
   CHANGES.publish("queue")
   def report(stage):
    with self.live_lock:
     if row["id"] in self.cancelled_scenarios:raise RuntimeError("Подготовка сценария отменена")
     self.live_messages[row["id"]]=(str(stage),time.time())
    CHANGES.publish("queue")
   if subscription_refresh:
    payload["_progress"]=report
    payload["_before_subscription_apply"]=begin_recovery
   if task_scenario:
    payload["_before_task_scenario_apply"]=begin_recovery
   if action in {"quick_scenario","task_switch_scenario","service_refresh_geodata","service_update_source","geodata_source_download","route_apply","configuration_apply","panel_update_install",*RUNTIME_ACTIONS}:
    payload["_job_id"]=row["id"]
    payload["_progress"]=report
    payload["_after_commit"]=after_commit.append
   message=self.execute(payload)
   if recovery_started:
    start=time.monotonic()
    self.recovery.flush(row["id"])
    recovery_times.append(f"запись журнала {time.monotonic()-start:.2f} с")
   state="done";message=str(message or "Изменения применены")
   if subscription_refresh:
    message+="\nОткат: "+(", ".join(recovery_times) if recovery_times else "снимок не потребовался.")
  except Exception as error:
   state="failed";message=str(error) or type(error).__name__
   if recovery_started:
    try:self.recovery.abort(row["id"])
    except Exception as rollback_error:message+="; ошибка отката: "+str(rollback_error)
  duration=time.monotonic()-clock;finished=time.time()
  with self.db() as db:
   db.execute("UPDATE jobs SET status=?,message=?,payload=NULL,updated=?,finished=?,duration=? WHERE id=?",(state,message,finished,finished,duration,row["id"]))
  with self.live_lock:
   self.live_messages.pop(row["id"],None)
   self.cancelled_scenarios.discard(row["id"])
  CHANGES.publish("queue")
  if recovery_started:
   try:self.recovery.finish(row["id"],state)
   except Exception as journal_error:
    print("Journal cleanup error:",journal_error,flush=True)
    return
  if state=="done":
   for cleanup in after_commit:
    try:cleanup()
    except OSError as cleanup_error:print("Service file cleanup error:",cleanup_error,flush=True)
 def close(self):
  self.stop.set();self.wake.set()
  if self.worker:self.worker.join(timeout=5)
