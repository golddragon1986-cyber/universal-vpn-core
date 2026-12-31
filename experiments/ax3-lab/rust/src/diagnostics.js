// Only a visible, unpaused monitor subscribes to flow data.
(()=>{
'use strict';
const words={
  'Все условия':'All conditions','Любое из условий':'Any condition','Исключение':'Exclusion',
  'С исключениями':'With exclusions',
  'Сайты, заблокированные в России':'Sites blocked in Russia',
  'Сайты, ограничивающие доступ из России':'Sites restricting access from Russia',
  'Сети Telegram':'Telegram networks',
  'RouterOS перенаправляет подключение в панель контейнера.':'RouterOS forwards this connection to the container panel.',
  'Клиент не входит в активные списки RouterOS.':'Client is outside active RouterOS lists.',
  'Для проверки маршрута укажите IP назначения, порт и транспорт.':'Enter a destination IP, port and transport to check the route.',
  'Путь зависит от других правил или состояния RouterOS.':'The path depends on other rules or RouterOS state.',
  'RouterOS отправляет DNS-запрос в контейнер.':'RouterOS redirects DNS to the container.',
  'Адрес принадлежит самому роутеру.':'The address belongs to the router.',
  'RouterOS отправляет пакет через контейнер.':'RouterOS routes the packet through the container.',
  'Выбран маршрут RouterOS в обход контейнера.':'The RouterOS route bypasses the container.',
  'Без IP клиента показаны возможные пути для разных политик.':'Without a client IP, paths for different policies are shown.',
  'Проверка входа RouterOS доступна только для IPv4.':'RouterOS ingress checks support IPv4 only.',
  'Нет данных RouterOS. Показана проверка правил ядра.':'RouterOS data unavailable. Showing core rules only.',
  'Запрос обрабатывает DNS контейнера.':'The container DNS service handles this request.',
  'Трассировщик':'Packet tracer','Активные соединения':'Active connections',
  'IP клиента':'Client IP','IP клиента или сеть':'Client IP or subnet',
  'Домен или IP назначения':'Destination domain or IP','Домен или IP':'Domain or IP',
  'Порт назначения':'Destination port','Порт клиента':'Client port',
  'IP для домена':'IP for domain','Транспорт':'Transport','Любой':'Any',
  'Протокол приложения':'Application protocol','Другой':'Other',
  'Дополнительные поля':'Additional fields','Сбросить':'Clear','Проверить':'Trace',
  'Все поля необязательны. Без параметров показаны возможные пути для всех клиентов.':
    'All fields are optional. Leave them empty to see possible paths for all clients.',
  'Трафик к адресату не отправляется. Для проверки IP-правил укажите IP домена в дополнительных полях.':
    'No traffic is sent to the destination. For IP rules, enter the domain IP under Additional fields.',
  'Укажите IP без маски или оставьте поле пустым.':'Use a single IP without a subnet mask or leave the field empty.',
  'Введите IP клиента или сеть в формате CIDR.':'Enter a client IP or a network in CIDR notation.',
  'Укажите домен или IP без схемы, пути и порта.':'Use a domain or IP without a scheme, path or port.',
  'Дополнительный IP можно задать только для домена.':'An additional IP can only be used with a domain.',
  'Проверьте IP назначения.':'Check the destination IP.',
  'Номер порта должен быть от 1 до 65535.':'Enter a port between 1 and 65535.',
  'Расчёт…':'Tracing…','Не удалось получить данные':'Could not load data',
  'Сначала заполните нужные поля или запустите проверку без параметров.':
    'Fill in any fields you need or run a trace without parameters.',
  'Состояние RouterOS':'RouterOS state','Клиент':'Client','Сценарий':'Scenario',
  'Политики клиентов':'Client policies','Путь в RouterOS':'RouterOS path',
  'Есть неприменённые изменения. Расчёт выполнен по действующей конфигурации.':
    'There are pending changes. This trace uses the applied configuration.',
  'Канал сценария':'Scenario channel','Правило клиента':'Client policy',
  'Персональный сценарий':'Personal scenario','Общий сценарий':'Shared scenario',
  'Фиксированный маршрут':'Fixed route','В обход ядра':'Bypass core',
  'Зависит от назначения':'Depends on destination','Вне списка клиентов':'Outside client list',
  'Вход не определён':'Ingress unknown','Вход в Mihomo':'Mihomo ingress',
  'Если пакет поступит в Mihomo':'If the packet reaches Mihomo',
  'Правила Mihomo не применяются.':'Mihomo rules do not apply.',
  'Результат в Mihomo':'Mihomo result','Возможные маршруты':'Possible routes',
  'Завершающее правило':'Final rule','Проверки правил':'Rule checks',
  'Нет данных о маршруте':'No route data','Показать все проверки':'Show all checks',
  'Пропущенные и несовпавшие правила скрыты.':'Skipped and unmatched rules are hidden.',
  'Правило':'Rule','Условие':'Condition','Выход':'Outbound','Маршрут':'Route',
  'Совпало':'Matched','Возможно':'Possible','Не совпало':'No match','Пропущено':'Skipped',
  'Ветка сценария':'Scenario branch','Возможная ветка':'Possible branch','Не хватает данных':'Missing data',
  'Клиент не задан':'Client not specified','Назначение не задано':'Destination not specified',
  'домен':'domain','IP назначения':'destination IP','порт назначения':'destination port',
  'порт клиента':'client port','протокол приложения':'application protocol','транспорт':'transport',
  'другие данные':'other data','Правила Mihomo':'Mihomo rules',
  'При неполных данных возможны разные результаты. Какая ветка сработает, зависит от недостающих параметров.':
    'Partial input can lead to different results. Missing parameters decide which branch is taken.',
  'Часть проверок не показана. Уточните запрос.':'Some checks could not be shown. Narrow your query.',
  'Окончательный сервер выбирается при подключении.':'The final server is chosen at connection time.',
  'Подставлены данные соединения. Расчёт использует текущие правила.':
    'Using connection details. This trace runs against the current rules.',
  'Только соединения, которые видит Mihomo. Все заполненные фильтры действуют одновременно.':
    'Only connections visible to Mihomo are shown. All non-empty filters must match.',
  'Данные обновляются…':'Refreshing…','Пауза':'Pause','Продолжить':'Resume','На паузе':'Paused',
  'Обновить':'Refresh','Снимок':'Snapshot','В ядре':'In core','Найдено':'Found','В выборке':'In snapshot',
  'Нет активных соединений':'No active connections','Совпадений нет':'No matches',
  'Выборка неполная. Фильтры применены к полученным соединениям.':
    'Snapshot incomplete. Filters apply to received connections.',
  'Назначение':'Destination','Трафик':'Traffic','Принято':'Received','Отправлено':'Sent',
  'Начало':'Started','Вход':'Inbound','Путь соединения':'Connection path','Путь':'Path',
  'Используются дополнительные фильтры':'Additional filters in use',
  'Сработавшие правила':'Matched rules','Проверить в трассировщике':'Open in tracer',
  'В последнем снимке этого соединения нет. Показаны последние полученные данные.':
    'This connection is missing from the latest snapshot. Showing its last recorded data.',
  'Ядро не передало полный путь правил.':'The core did not provide the full rule path.',
  'Ядро не передало цепочку выходов.':'The core did not provide the outbound chain.',
  'Закрыть':'Close','Назад':'Previous','Далее':'Next','Строки':'Rows',
  'Правила изменились после расчёта. Повторите проверку.':'Rules changed after this trace. Run it again.',
  'Время обновления':'Updated','Показана последняя полученная выборка.':'Showing the last received snapshot.',
  'Через роутер':'Via router','Напрямую через ядро':'Direct via core','Заблокировано':'Blocked',
  'Основной маршрут':'Main route','Все остальные назначения':'All other destinations'
};
// Result codes are fixed by the panel. Keep router values and client labels
// in text nodes so local names never become HTML or translation keys.
const checks=[
  ['router','Связь и правила RouterOS','RouterOS connectivity and rules'],
  ['guard','Аварийный режим RouterOS','RouterOS emergency mode'],
  ['dns','DNS и FakeIP','DNS and FakeIP'],
  ['vpn','VPN-соединения','VPN connections'],
  ['pools','Балансировщики','Load balancers'],
  ['clients','Сценарии клиентов','Client scenarios'],
  ['route','Фактический маршрут','Observed route'],
  ['config','Ошибки и конфликты','Errors and conflicts']
];
const messages={
  checked:['Проверено записей','Records checked'],
  nameMatch:['Имя совпадает','Name matches'],
  nameMismatch:['Имя не совпадает','Name mismatch'],
  namesUnavailable:['Не удалось сверить имена RouterOS','Could not verify RouterOS names'],
  missing:['Запись отсутствует','Missing entry'],
  inactive:['Маршрут неактивен','Inactive route'],
  order:['Нарушен порядок правил','Rule order has changed'],
  changed:['Изменены поля','Fields changed'],
  disabled:['Запись отключена','Disabled entry'],
  conflict:['Конфликт записей','Conflicting entries'],
  recovery:['Остались операции отката','Rollback operations pending'],
  noRouter:['Подключение к RouterOS не настроено','RouterOS access is not configured'],
  routerError:['Не удалось сверить правила RouterOS','Could not check RouterOS rules'],
  guardOff:['Контроль отказа контейнера не установлен','Container failure monitoring is not installed'],
  guardNormal:['Контейнер работает в штатном режиме','Container is running normally'],
  guardUnstable:['Проверка контейнера нестабильна','Container health checks are unstable'],
  guardEmergency:['Включён аварийный режим','Emergency routing is active'],
  guardDamaged:['Нарушена конфигурация Netwatch или аварийных правил','Netwatch or emergency rules are incomplete or inconsistent'],
  guardPrerequisite:['Не выполнены условия аварийного режима','Emergency mode prerequisites are not met'],
  guardError:['Не удалось проверить аварийный режим RouterOS','Could not check RouterOS emergency mode'],
  guardOpen:['При отказе трафик пойдёт напрямую через провайдера','During an outage, traffic goes directly to the ISP'],
  guardClosed:['При отказе прямой выход для защищённого трафика блокируется','During an outage, direct access is blocked for protected traffic'],
  guardIndividual:['Защищённых IPv4-адресов и сетей','Protected IPv4 addresses and networks'],
  guardDns:['Резервный DNS вернул реальный IPv4-адрес','Fallback DNS returned a real IPv4 address'],
  guardDnsError:['Сбой проверки резервного DNS','Fallback DNS check failed'],
  resolver:['Ответ DNS через API Mihomo','Mihomo DNS API response'],
  listener:['Ответ клиенту','Client response'],
  resolverError:['Не удалось получить адрес через Mihomo','Mihomo could not resolve the domain'],
  dnsError:['DNS на порту 53 не вернул адрес','DNS on port 53 returned no address'],
  noFake:['Нет условий для выдачи FakeIP','No rules request FakeIP'],
  unexpectedFake:['Ожидался RealIP, получен FakeIP','Expected RealIP, received FakeIP'],
  expectedFake:['Ожидался FakeIP, получен RealIP','Expected FakeIP, received RealIP'],
  fakeNotVerified:['Для контрольных доменов выдача FakeIP не подтверждена правилами','The rules do not establish that the sample domains require FakeIP'],
  fakeUnknown:['На контрольных доменах получены только реальные адреса','No synthetic address observed for the sample domains'],
  vpnOk:['Канал доступен','Channel reachable'],
  poolOk:['Группа передаёт трафик','Group responds'],
  poolAbsent:['Группа отсутствует в ядре или пуста','Group missing or empty in core'],
  emptyPool:['В группе нет подходящих участников','No eligible group members'],
  fallback:['Сработал резервный маршрут','Fallback route selected'],
  vpnError:['Нет ответа через канал','No response on this channel'],
  poolError:['Нет ответа через группу','No response through this group'],
  noVpn:['Нет включённых соединений','No enabled connections'],
  noPools:['Балансировщики не используются','No load balancers in use'],
  poolsUnavailable:['Не удалось определить используемые группы. Проверьте конфигурацию.','Could not determine which groups are in use. Check the configuration.'],
  noClients:['Нет активных назначений','No active assignments'],
  clients:['Проверено назначений','Assignments checked'],
  assignment:['Сценарий или его канал недоступен','Scenario or its channel is unavailable'],
  clientChannel:['Назначенный канал не найден','Assigned channel not found'],
  clientsError:['Ошибка политик клиентов','Invalid client policies'],
  selector:['Основной маршрут совпадает','Main route matches'],
  selectorMismatch:['Основной маршрут отличается','Main route differs'],
  selectorError:['Не удалось прочитать основной маршрут','Could not read the main route'],
  matched:['Маршрут совпадает','Observed route matches'],
  routeMismatch:['Ожидалось → зафиксировано','Expected → observed'],
  traceBusy:['Трассировщик занят','Tracer busy'],
  noFlow:['Нет соединений с однозначным маршрутом для сравнения','No connections with a definite route to compare'],
  traceError:['Не удалось сравнить маршруты','Could not compare routes'],
  activeOk:['Действующая конфигурация собирается без ошибок','Applied configuration builds successfully'],
  draftOk:['Черновик собирается без ошибок','Draft builds successfully'],
  activeError:['Ошибка действующей конфигурации','Applied configuration error'],
  draftError:['Ошибка в черновике','Draft error'],
  nodeConflict:['Правки расходятся с подпиской','Local changes conflict with the subscription'],
  staleNode:['Соединение отсутствует в обновлённой подписке','Connection missing from the updated subscription'],
  shadowed:['Одинаковые условия ведут на разные маршруты','Identical conditions use different routes'],
  unavailable:['Этап не удалось завершить','Could not finish this check']
};
const advice={
  router:['Откройте «Настройки ядра» и сверьте правила RouterOS перед восстановлением.','Open Core settings and review RouterOS rules before restoring them.'],
  routerError:['Проверьте доступ к REST, сертификат и права учётной записи RouterOS.','Check REST access, the certificate and RouterOS account permissions.'],
  noRouter:['Укажите параметры подключения в быстрой настройке.','Enter RouterOS connection settings in Quick setup.'],
  guard:['Проверьте Netwatch uvpn-guard и правила аварийного режима в RouterOS.','Review the uvpn-guard Netwatch entry and emergency rules in RouterOS.'],
  guardOff:['В разделе «Настройки ядра» откройте «Аварийный режим» и выберите «Настроить контроль».','In Core settings, open Emergency routing and choose Configure monitoring.'],
  guardUnstable:['Проверьте ответы DNS контейнера и повторите проверку через минуту.','Check container DNS responses and retry in a minute.'],
  guardEmergency:['Проверьте контейнер, его диск, сеть VETH и DNS. После восстановления повторите проверку.','Check the container, storage, VETH network and DNS. Run the check again after recovery.'],
  guardError:['Проверьте доступ панели к Netwatch и правилам через REST RouterOS.','Check panel access to Netwatch and firewall rules over RouterOS REST.'],
  guardDnsError:['Проверьте доступ к резервному DNS. Он должен работать независимо от контейнера.','Check access to fallback DNS. It must work independently of the container.'],
  recovery:['Проверьте незавершённый откат в разделе «Настройки ядра».','Review pending rollback in Core settings.'],
  dns:['В разделе DNS проверьте ответы серверов и режим действующего сценария.','Check server responses and the active scenario mode under DNS.'],
  fakeUnknown:['В «Проверке DNS» запросите домен, который точно попадает под правило FakeIP.','In DNS check, query a domain covered by a FakeIP rule.'],
  vpn:['Проверьте серверы подписки и доступ к www.gstatic.com через указанные каналы.','Check subscription servers and access to www.gstatic.com through these channels.'],
  pools:['Проверьте участников, условия отбора и резервный маршрут в разделе «Балансировка».','Review members, filters and fallback in Load balancing.'],
  clients:['Откройте «Клиенты» и проверьте назначение сценария и канала.','Review scenario and channel assignments under Clients.'],
  route:['Сверьте правило в трассировщике. После изменения настроек повторите проверку на новом соединении.','Review the matching rule in the tracer. After changes, repeat with a new connection.'],
  noFlow:['Откройте сайт с устройства, которое использует Mihomo, и повторите проверку.','Open a site on a device using Mihomo and run the check again.'],
  selectorMismatch:['Сверьте основной маршрут на главной странице с выбранным каналом в ядре.','Compare the main route on Overview with the channel selected by the core.'],
  config:['Исправьте указанную ошибку и повторите проверку перед применением.','Correct the reported problem and check again before applying.'],
  nodeConflict:['В разделе VPN сравните локальные изменения с обновлённой подпиской.','Compare local edits with the updated subscription under VPN.'],
  shadowed:['В разделе «Правила» проверьте порядок и область действия этих условий.','Review the order and scope of these conditions under Rules.'],
  unavailable:['Проверьте связь с панелью и повторите проверку.','Check the panel connection and retry.']
};
for(const [,ru,en] of checks)words[ru]=en;
for(const [ru,en] of [...Object.values(messages),...Object.values(advice)])words[ru]=en;
Object.assign(words,{
  'Действующие настройки':'Applied settings','Действующие настройки и черновик':'Applied settings and draft',
  'Проверено':'Checked','Изменения не применялись':'No changes were applied',
  'Проверить конфигурацию':'Check configuration','Проверить снова':'Check again',
  'Конфигурация':'Configuration','Последняя проверка':'Last check',
  'Проверка ещё не выполнялась. Будут проверены RouterOS, аварийный режим, DNS, VPN, балансировщики, клиенты, маршруты и конфликты.':'No checks yet. Review RouterOS, emergency mode, DNS, VPN, load balancers, clients, routes and conflicts.',
  'Этот отчёт не включает аварийный режим RouterOS. Нажмите «Проверить снова».':'This report does not include RouterOS emergency mode. Click Check again.',
  'Не удалось прочитать отчёт проверки':'Could not load the last report',
  'Отчёт не сохранён. Предыдущий отчёт остался на роутере.':'Could not save this report. The previous report remains on the router.',
  'Записи RouterOS':'RouterOS entries','Поиск по таблице или параметрам':'Search by table or parameters',
  'Проверка конфигурации':'Configuration check','Проверка остановлена':'Check stopped',
  'Выполняется проверка':'Checking configuration','Конфигурация изменилась. Повторите проверку.':'Configuration changed. Run the check again.',
  'Обнаружены ошибки':'Errors found','Есть замечания':'Needs attention','Проверки пройдены':'Checks passed',
  'Ошибок':'Errors','Замечаний':'Warnings','Пропущено':'Skipped','Проверяется':'Checking','В ожидании':'Waiting',
  'Не требуется':'Not applicable','В порядке':'Passed','Нужно проверить':'Review','Ошибка':'Error',
  'Проверяется действующая конфигурация. Черновик проверяется отдельно на последнем этапе.':'Testing the active configuration. The draft is validated separately in the last step.',
  'Проверяется действующая конфигурация. Изменения не применяются.':'Testing the active configuration. No changes are applied.',
  'Сравниваем текущие правила и решения Mihomo для активных соединений.':'Comparing current rules with Mihomo decisions for active connections.',
  'Черновик':'Draft','Действующая':'Applied','Остановить':'Stop'
});

const styleText=[
  '#diagnostics .dg-record-link{font-weight:500;color:var(--blue);text-decoration:underline;text-underline-offset:3px;cursor:pointer}',
  '#diag-records{--dialog-width:960px;--dialog-padding:0}',
  '#diag-records .dg-record-controls{padding:16px;display:grid;gap:12px}',
  '#diag-records .dg-record-controls input{width:100%}',
  '#diag-records .dg-record-list{max-height:calc(100dvh - 180px);overflow:auto;border-top:1px solid var(--line);overscroll-behavior:contain}',
  '#diag-records .dg-record{display:grid;grid-template-columns:30px minmax(125px,1fr) minmax(0,3fr) minmax(95px,.75fr);gap:10px;padding:12px 16px;font-size:13px;border-bottom:1px solid var(--line)}',
  '#diag-records .dg-record>*{overflow-wrap:anywhere;min-width:0}',
  '#diag-records .dg-record .dg-expr{font-size:12px}',
  '@media(max-width:720px){',
  '  #diag-records .dg-record{grid-template-columns:25px minmax(0,1fr) auto;gap:5px}',
  '  #diag-records .dg-record .dg-expr{grid-column:2/-1;grid-row:2}',
  '  #diag-records .dg-record>div{max-width:100px}',
  '}',
  '@container diagnostics (min-width:641px) and (max-width:795px){',
  '  #diagnostics .dg-toolbar button{padding-inline:6px}',
  '}',
  '@container diagnostics (max-width:540px){',
  '  #diagnostics .dg-toolbar .segments.dg-tabs{grid-template-columns:repeat(2,minmax(0,1fr))}',
  '  #diagnostics .dg-toolbar .segments.dg-tabs:has(#diag-health[hidden]){grid-template-columns:1.16fr 1.15fr .85fr}',
  '}',
  '#diagnostics .dg-check{padding:0;overflow-wrap:anywhere}',
  '#diagnostics .dg-check>.dg-head{padding:var(--inset) var(--inset) 8px}',
  '#diagnostics .dg-check>small{display:block;margin:0 var(--inset) var(--inset)}',
  '#diagnostics .dg-check progress{display:block;width:calc(100% - 2*var(--inset));margin:4px var(--inset) 10px;height:7px;accent-color:var(--blue)}',
  '#diagnostics .dg-check details{border-top:1px solid var(--line)}',
  '#diagnostics .dg-check summary{cursor:pointer;display:grid;align-items:center;gap:10px;grid-template-columns:24px minmax(0,1fr) auto auto 14px;padding:13px var(--inset);font-size:13px}',
  '#diagnostics .dg-check summary::-webkit-details-marker{display:none}',
  '#diagnostics .dg-check summary:after{content:"";width:7px;height:7px;justify-self:center;border:solid var(--muted);border-width:0 2px 2px 0;transform:rotate(-45deg)}',
  '#diagnostics .dg-check details[open] summary:after{transform:rotate(45deg)}',
  '#diagnostics .dg-number{color:var(--muted);text-align:center}',
  '#diagnostics .dg-check summary:hover{background:var(--alt)}',
  '#diagnostics .dg-findings{display:grid;gap:8px;margin:0 var(--inset) 15px calc(var(--inset) + 34px);font-size:13px}',
  '#diagnostics .dg-finding{display:flex;align-items:baseline;gap:3px 12px;flex-wrap:wrap;min-width:0}',
  '#diagnostics .dg-finding>*{min-width:0}',
  '#diagnostics .dg-tip{color:var(--ink);border-inline-start:2px solid var(--blue);padding-inline-start:10px;margin:2px 0}',
  '@container diagnostics (max-width:640px){',
  '  #diagnostics #diag-check{width:100%}',
  '  #diagnostics .dg-check summary{grid-template-columns:18px minmax(0,1fr) auto 12px;gap:3px 8px}',
  '  #diagnostics .dg-check summary>span:last-child{grid-area:2/2/3/4}',
  '  #diagnostics .dg-check summary:after{grid-area:1/4/3/5}',
  '  #diagnostics .dg-findings{margin-left:var(--inset)}',
  '}',
  '#diagnostics{container:diagnostics / inline-size}',
  '#diagnostics .dg-wrap{display:grid;grid-template-columns:minmax(0,1fr);gap:14px;min-width:0}',
  '#diagnostics .dg-form{gap:12px}',
  '#diagnostics .dg-toolbar{display:flex;align-items:center;justify-content:space-between;flex-wrap:wrap;gap:8px 12px}',
  '#diagnostics .dg-toolbar>.segments,#diagnostics .dg-toolbar button{flex:none}',
  '@container diagnostics (max-width:640px){',
  '  #diagnostics .dg-toolbar>.segments{width:100%}',
  '  #diagnostics .dg-toolbar button{flex:1 1 auto}',
  '}',
  '#diagnostics .dg-fields{display:grid;grid-template-columns:1.15fr 1.6fr .82fr .68fr;gap:12px}',
  '#diagnostics .dg-extra{display:grid;grid-template-columns:1.15fr 1.6fr .82fr .68fr;gap:12px}',
  '#diagnostics .dg-field{display:grid;grid-template-rows:auto var(--control-height);align-content:end;min-width:0;gap:5px}',
  '#diagnostics .dg-field>span{font-size:13px;color:var(--muted)}',
  '#diagnostics :is(button,input,select){min-width:0;font-size:13px}',
  '#diagnostics button{white-space:normal}',
  '#diagnostics .dg-field :is(input,select){width:100%;margin:0;padding-inline:9px;text-overflow:ellipsis}',
  '#diagnostics .dg-more>summary{cursor:pointer;color:var(--blue);font-size:13px;width:fit-content}',
  '#diagnostics .dg-sources{margin:0;padding-left:22px;font-size:13px}',
  '#diagnostics .dg-more[open] summary{margin-bottom:10px}',
  '#diagnostics .dg-more[open]{border-top:1px solid var(--line);padding-top:10px}',
  '#diagnostics .dg-commands{justify-content:flex-end;gap:7px}',
  '#diagnostics .dg-help{flex:1 1 270px;color:var(--muted);font-size:13px}',
  '#diagnostics .dg-error{color:var(--red);font-size:13px}',
  '#diagnostics .dg-accent{color:var(--blue)}',
  '#diagnostics .dg-counter{display:inline-flex;align-items:baseline;gap:6px}',
  '#diagnostics .dg-head{display:flex;align-items:center;justify-content:space-between;gap:10px;flex-wrap:wrap}',
  '#diagnostics .dg-head>*{min-width:0}',
  '#diagnostics .dg-group{display:flex;gap:6px 14px;align-items:center;flex-wrap:wrap;min-width:0}',
  '#diagnostics .dg-panel{display:grid;gap:10px;grid-template-columns:minmax(0,1fr);scroll-margin-top:calc(var(--bar) + 10px)}',
  '#diagnostics .dg-meta{display:grid;grid-template-columns:repeat(auto-fit,minmax(min(150px,100%),1fr));gap:10px 16px}',
  '#diagnostics .dg-meta>div{display:grid;gap:3px;align-content:start;min-width:0}',
  '#diagnostics .dg-meta b{font-weight:560;font-size:13px}',
  '#diagnostics .dg-target small{display:block}',
  '#diagnostics .dg-wrap{scroll-margin-block-start:calc(var(--bar) + 10px)}',
  '#diagnostics .dg-more:not([open]) .dg-active-filters{margin-left:10px;color:var(--orange)}',
  '#diagnostics .dg-more[open] .dg-active-filters{display:none}',
  '#diagnostics .dg-tag{display:inline-flex;align-items:center;border:1px solid currentColor;border-radius:6px;padding:2px 6px;font-size:12px;font-weight:600;line-height:1.4;max-width:100%}',
  '#diagnostics .dg-chain{display:flex;flex-wrap:wrap;align-items:center;gap:4px 8px;line-height:1.5}',
  '#diagnostics .dg-chain>span{min-width:0}',
  '#diagnostics .dg-chain>span:not(.dim){font-weight:560}',
  '#diagnostics .dg-outcome{border-top:1px solid var(--line);display:grid;gap:5px;padding-top:10px}',
  '#diagnostics .dg-event{border-inline-start:3px solid var(--blue);padding:10px 12px;background:#121b29;border-radius:6px;min-width:0}',
  '#diagnostics .dg-event+.dg-event{margin-top:5px}',
  '#diagnostics .dg-steps{font-size:13px}',
  '#diagnostics .dg-step{display:grid;grid-template-columns:125px minmax(0,1.35fr) minmax(0,1fr);gap:12px;align-items:start;padding:11px 0;border-bottom:1px solid var(--line)}',
  '#diagnostics .dg-step:last-child{border-bottom:0;padding-bottom:0}',
  '#diagnostics .dg-child{border-inline-start:2px solid #3e567d;padding-left:12px}',
  '#diagnostics .dg-kind{font-size:12px;color:var(--blue);font-weight:600}',
  '#diagnostics .dg-expr{font-family:ui-monospace,Consolas,monospace;white-space:pre-wrap;overflow-wrap:anywhere}',
  '#diagnostics .dg-rule-line{display:flex;gap:6px;align-items:baseline;flex-wrap:wrap}',
  '#diagnostics .dg-rule-line>*{min-width:0}',
  '#diagnostics .dg-pager{justify-content:flex-end;font-size:13px;gap:8px;flex-wrap:wrap}',
  '#diagnostics .dg-pager button{min-width:74px}',
  '#diagnostics .dg-table{table-layout:fixed;width:100%;border-collapse:collapse}',
  '#diagnostics .dg-table :is(td,th){min-width:0;text-align:left;overflow-wrap:anywhere;padding:10px 7px}',
  '#diagnostics .dg-table th:nth-child(1){width:17%}',
  '#diagnostics .dg-table th:nth-child(2){width:25%}',
  '#diagnostics .dg-table th:nth-child(3){width:20%}',
  '#diagnostics .dg-table th:nth-child(4){width:17%}',
  '#diagnostics .dg-table th:nth-child(5){width:14%}',
  '#diagnostics .dg-table :is(td,th):last-child{width:72px;text-align:right}',
  '#diagnostics .dg-table small{display:block;font-size:12px;margin-top:3px}',
  '#diagnostics .dg-table :is(.dg-source,.dg-target){font-weight:560}',
  '#diagnostics .dg-table tr.dg-current td{background:#1d304b}',
  '#diagnostics .dg-table td button[aria-pressed=true]{color:var(--blue);border-color:var(--blue)}',
  '#diagnostics .dg-table td span.dg-bytes{white-space:nowrap;display:block;font-size:12px}',
  '#diagnostics .dg-trace-input{color:var(--muted);font-size:13px}',
  '#diagnostics .dg-mobile{display:none}',
  '@container diagnostics (max-width:850px){',
  '  #diagnostics .dg-fields,#diagnostics .dg-extra{grid-template-columns:repeat(2,minmax(0,1fr));gap:8px 12px}',
  '  #diagnostics .dg-table,#diagnostics .dg-table tbody{display:block}',
  '  #diagnostics .dg-table thead{position:absolute;height:1px;width:1px;overflow:hidden;clip-path:inset(50%)}',
  '  #diagnostics .dg-table tr{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:8px 12px;border-top:1px solid var(--line);padding:10px 0}',
  '  #diagnostics .dg-table tr.dg-current{background:#1d304b}',
  '  #diagnostics .dg-table td,#diagnostics .dg-table td:last-child{display:block;width:auto;border:0;text-align:left;padding:0}',
  '  #diagnostics .dg-mobile{display:block;margin-bottom:3px;color:var(--muted);font-size:12px}',
  '  #diagnostics .dg-table td:last-child{align-self:end;justify-self:end}',
  '  #diagnostics .dg-step{grid-template-columns:106px minmax(0,1fr);gap:6px 10px}',
  '  #diagnostics .dg-step>div:last-child{grid-column:2}',
  '}',
  '@container diagnostics (max-width:540px){',
  '  #diagnostics .dg-fields .dg-field:nth-child(-n+2),#diagnostics .dg-extra .dg-field:nth-child(2){grid-column:1/-1}',
  '  #diagnostics .dg-head{align-items:flex-start}',
  '  #diagnostics .dg-step{grid-template-columns:minmax(0,1fr)}',
  '  #diagnostics .dg-step>div:last-child{grid-column:auto}',
  '  #diagnostics .dg-commands{width:100%}',
  '  #diagnostics .dg-commands button{flex:1;padding-inline:6px}',
  '  #diagnostics .segments{display:grid;grid-template-columns:1.16fr 1.15fr .85fr;justify-self:stretch}',
  '  #diagnostics .segments.sp-mode{grid-template-columns:repeat(2,minmax(0,1fr))}',
  '  #diagnostics .segments button{white-space:normal;padding-inline:4px;min-width:0;overflow-wrap:anywhere}',
  '}'
].join('\n');

const raw=(text,cls='',tag='span')=>{const n=el(tag,cls,text);n.translate=false;return n};
let catalog={};
function scenarioLink(row,cls='',tag='span'){
  const name=row?.scenario;
  if(!name)return '';
  const node=raw(name,cls,tag);
  return window.editorLinks?.scenario(row.scenario_id,name,node)??node
}
// Live flows keep their original decision. Index alone cannot identify
// a shared rule after a reload; verify the applied condition and destination.
function reference(step){
  if(step?.kind==='SubRules'&&step.scenario_id)return {kind:'scenario',id:step.scenario_id};
  if(step?.rule_uid){
    const ref=window.ruleIdentity?.ruleRef(catalog,step.rule_uid);
    if(ref?.kind==='scenarioRule'&&ref.id!==step.scenario_id)return;
    return ref;
  }
  if(!step?.scenario_id||!step.index||!step.kind)return;
  const id=step.scenario_id;
  if(step.rule_id)return {kind:'rule',id:step.rule_id};
  if(step.route_id)return {kind:'route',id:step.route_id};
  if(step.table)return {kind:'scenarioRule',id};
  if(catalog.active!==id||catalog.pending)return;
  const net=catalog.network||{},offset=step.index-1-(net.route_start||0);
  if(offset<0)return;
  const owners=list(net.route_owners);
  const rule=list(catalog.rules)[step.index-1];
  if(!window.scenarioRules?.matchesApplied(rule,step))return;
  if(offset>=owners.length){
    const set=window.scenarioRules?.scenarioSet(catalog,step);
    return {kind:'scenarioRule',id,name:set?.name,excluded:set?.excluded,preset:set?.preset}
  }
  const owner=owners[offset];
  if(!owner)return;
  const row=owner>0?net.rules?.[owner-1]:net.routes?.[-owner-1];
  if(row?.id)return {kind:owner>0?'rule':'route',id:row.id,name:row.name}
}
function ruleLink(step,name,node,target=reference(step)){
  const links=window.editorLinks;
  if(!links||!target?.kind)return node;
  return target.kind==='scenarioRule'?links.scenarioRule(target.id,step,name,node):
    links[target.kind](target.id,name,node)
}
function compactCondition(hit){
  if(!hit)return '';
  // An old flow can outlive its rule. Summarise only the recorded condition.
  const guarded=/^\(\(NOT,\(!\(RuleSet,RU-BLOCKED-EXCLUDED\)\)\) && \(RuleSet,(blocked-from-ru|blocked-for-ru)\)\)$/.exec(hit.payload);
  if(hit.kind==='AND'&&guarded)return guarded[1]+' · '+(window.uiText?.('С исключениями')||'С исключениями');
  const first=/^\(\((?:DomainSuffix|Domain|RuleSet|IPCIDR),([^(),\s]{1,64})\) \|\| /.exec(hit.payload);
  if(hit.kind==='OR'&&first)return first[1]+' · …';
  return {AND:'Все условия',OR:'Любое из условий',NOT:'Исключение'}[hit.kind]||'';
}
function sourceLine(v,ref){
  if(!ref?.scenario_id)return raw(v,'','li');
  return wrap('li','',raw(ref.address+' → '),scenarioLink({scenario_id:ref.scenario_id,scenario:ref.name}))
}
const wrap=(tag,cls,...children)=>{const n=el(tag,cls);n.append(...children);return n};
const box=(cls,...children)=>wrap('div',cls,...children);
const group=(...children)=>box('dg-group',...children);
const hint=label=>el('p','hint',label);
const pill=(label,color)=>el('span','dg-tag '+color,label);
const count=(label,n)=>wrap('span','dg-counter',el('small','',label),el('b','',fmt(n)));
const btn=(id,label,fn)=>{const b=button(label,fn);if(id)b.id=id;return b};
const eId=r=>String(r.id||JSON.stringify([r.source,r.source_port,r.host,r.ip,r.port,r.network,r.start]));
const startTime=value=>Number.isFinite(+value)?(+value<1e12?+value*1000:+value):Date.parse(value)||0;
const clock=(value,date=false)=>{
  const t=startTime(value)/1000;
  return t>0?(date?new Date(t*1000).toLocaleDateString('ru-RU')+' · ':'')+timestamp(t):'—'
};
const routeLabels=new Map([['LOADBALANCE',sharedPoolLabel],[sharedPoolLabel,sharedPoolLabel],['TRANSIT','Через роутер'],['DIRECT','Напрямую через ядро'],['REJECT','Заблокировано'],['SELECTOR','Основной маршрут']]);
function routeNode(name){
  const standard=routeLabels.get(name);
  if(!standard)return raw(name,'dg-accent');
  const label=el('span',name==='REJECT'?'negative':'dg-accent',standard);
  label.title=routeCaption(name);
  return label
}
function chain(names){
  const line=box('dg-chain');
  for(const name of names.filter(Boolean)){
    if(line.childNodes.length)line.append(el('span','dim','→'));
    line.append(routeNode(name))
  }
  return line
}
function meta(items){
  const host=box('dg-meta');
  for(const [label,value] of items)if(value)host.append(box('',el('small','',label),value instanceof Node?value:raw(value,'','b')));
  return host
}
function address(ip,port){
  const host=ip&&ip.includes(':')?'['+ip+']':ip||'—';
  return port?host+':'+port:host
}
function destination(row){
  const dest=box('dg-target');
  dest.append(raw(address(row.host||row.ip,row.port)));
  if(row.ip&&row.host&&row.ip!==row.host)dest.append(raw(row.ip,'','small'));
  return dest
}
function condition(step){
  const title=box('dg-rule-line');
  if(step.index)title.append(raw('№ '+step.index,'dim'));
  const ref=reference(step),label=ref?.name||step.rule_name;
  const kind=raw(step.kind,'dg-kind');
  title.append(label||step.kind==='SubRules'?kind:ruleLink(step,step.kind,kind));
  if(step.scenario)title.append(scenarioLink(step,'dim'));
  const detail=box('');detail.append(title);
  if(label)detail.append(ruleLink(step,label,ref?.preset?el('b','',label):raw(label,'','b'),ref));
  if(ref?.excluded)detail.append(hint('С исключениями'));
  if(step.rule_uid)detail.append(raw('ID · '+step.rule_uid,'dg-expr','small'));
  if(step.payload)detail.append(raw(step.payload,'dg-expr','div'));
  else if(String(step.kind).toUpperCase()==='MATCH')detail.append(hint('Все остальные назначения'));
  if(step.table&&!step.scenario)detail.append(raw(step.table,'dim','small'));
  return detail
}
const missingFields={client:'IP клиента',host:'домен',ip:'IP назначения',port:'порт назначения',
  source_port:'порт клиента',network:'транспорт',protocol:'протокол приложения',other:'другие данные'};
const verdicts={match:['Совпало','positive'],possible:['Возможно','warn'],miss:['Не совпало','dim'],
  branch:['Ветка сценария','dg-accent'],skipped:['Пропущено','dim']};

function stepNode(step){
  const missing=list(step.missing);
  const badge=step.state==='branch'&&missing.length?['Возможная ветка','warn']:verdicts[step.state]||verdicts.possible;
  const result=box('',pill(...badge));
  if(missing.length){
    const why=box('hint',el('span','','Не хватает данных'));
    for(const [idx,key] of missing.entries())why.append(idx?', ':' · ',el('span','',missingFields[key]||'другие данные'));
    result.append(why)
  }
  const exit=box('');
  if(step.kind==='SubRules'&&step.scenario)exit.append(scenarioLink(step));
  else if(['branch','miss','skipped'].includes(step.state))exit.append(routeNode(step.target_label||step.target));
  else{
    exit.append(chain(list(step.chain).length?step.chain:[step.target]));
    if(step.dynamic)exit.append(hint('Окончательный сервер выбирается при подключении.'))
  }
  return box('dg-step'+(step.depth?' dg-child':''),result,condition(step),exit)
}

// Parse addresses locally, without resolving names. Canonicalizing the host
// covers compressed IPv6 and its IPv4 tail. Query data never leaves the tab.
function ipBytes(s){
  if(/^\d{1,3}(?:\.\d{1,3}){3}$/.test(s)){
    const parts=s.split('.').map(Number);
    return parts.every(v=>v<256)?parts:null
  }
  if(!s.includes(':')||!/^[a-f0-9:.]+$/i.test(s))return null;
  try{
    const [left,right]=new URL('http://['+s+']/').hostname.slice(1,-1).split('::');
    const words=part=>part?part.split(':').map(w=>parseInt(w,16)):[];
    const a=words(left),b=words(right);
    return [...a,...Array(8-a.length-b.length).fill(0),...b].flatMap(n=>[n>>8,n&255])
  }catch{return null}
}
function addressMatch(query,allowPrefix){
  const [addr,mask,...rest]=query.split('/');
  const bytes=ipBytes(addr);
  if(!bytes||rest.length||mask!==undefined&&(!allowPrefix||!/^\d{1,3}$/.test(mask)))return null;
  const bits=mask===undefined?bytes.length*8:Number(mask);
  if(bits>bytes.length*8)return null;
  const whole=bits>>3,tail=bits%8;
  return candidate=>{
    const value=ipBytes(String(candidate||''));
    if(!value||value.length!==bytes.length)return false;
    for(let i=0;i<whole;i++)if(value[i]!==bytes[i])return false;
    return !tail||!((value[whole]^bytes[whole])>>(8-tail))
  }
}
function filterRows(rows,q){
  const src=q.client&&addressMatch(q.client,true);
  const dst=q.destination.toLowerCase().replace(/\.$/,'');
  const ip=dst&&addressMatch(dst,false),extra=q.ip&&addressMatch(q.ip,false);
  return rows.filter(r=>
    (!q.client||src(r.source))&&
    (!dst||(ip?ip(r.ip)||ip(r.host):String(r.host||'').toLowerCase().includes(dst)))&&
    (!q.ip||extra(r.ip))&&
    (!q.port||Number(q.port)===Number(r.port))&&
    (!q.source_port||Number(q.source_port)===Number(r.source_port))&&
    (!q.network||q.network===String(r.network).toLowerCase()))
}
function input(id,placeholder,numeric=false){
  const node=el('input');node.id='diag-'+id;node.placeholder=placeholder;
  node.type='text';node.autocomplete='off';node.spellcheck=false;node.maxLength=numeric?5:255;
  if(numeric)node.inputMode='numeric';
  return node
}
function menu(id,choices){
  const node=el('select');node.id='diag-'+id;
  for(const [key,name] of choices)node.add(new Option(name,key));
  return node
}
function field(name,node){return wrap('label','dg-field',el('span','',name),node)}

const perPage=25;
function pager(total,current,go){
  const p=box('flex dg-pager');
  if(total<=perPage){p.hidden=true;return p}
  const from=current*perPage;
  const prev=button('Назад',()=>go(current-1),current===0);
  const next=button('Далее',()=>go(current+1),from+perPage>=total);
  p.append(el('small','','Строки'),raw((from+1)+'–'+Math.min(from+perPage,total)+' / '+total),prev,next);
  return p
}
const ingressLabels={dns:'DNS',personal:'Персональный сценарий',general:'Общий сценарий',forced:'Фиксированный маршрут',
  bypass:'В обход ядра',conditional:'Зависит от назначения',outside:'Вне списка клиентов',unknown:'Вход не определён'};

function traceSummary(data,q,fromFlow){
  const ingress=data.ingress||{},steps=list(data.steps);
  const root=box('box dg-panel');
  const head=box('dg-head',el('h2','','Состояние RouterOS'),
    pill(ingressLabels[ingress.mode]||ingressLabels.unknown,ingress.certain?'positive':'warn'));
  if(fromFlow)root.append(hint('Подставлены данные соединения. Расчёт использует текущие правила.'));
  if(data.pending)root.append(el('div','warn','Есть неприменённые изменения. Расчёт выполнен по действующей конфигурации.'));
  root.append(head,meta([
    ['Клиент',ingress.client||q.client||el('span','dim','Клиент не задан')],
    ['Правило клиента',ingress.source],['Сценарий',scenarioLink(ingress)],
    ['Канал сценария',ingress.channel&&routeNode(ingress.channel)],['DNS',ingress.dns]
  ]));
  if(ingress.reason)root.append(hint(ingress.reason));
  if(list(ingress.router_path).length)root.append(el('h3','','Путь в RouterOS'),chain(ingress.router_path));
  if(list(ingress.sources).length){
    const sources=wrap('details','dg-more',wrap('summary','',el('span','','Политики клиентов'),raw(' · '+ingress.sources.length)),
      wrap('ul','dg-sources',...ingress.sources.map((v,i)=>sourceLine(v,ingress.source_refs?.[i]))));
    sources.open=ingress.sources.length<=4;
    root.append(sources)
  }
  if(ingress.mode==='dns'){
    root.append(el('p','positive','Запрос обрабатывает DNS контейнера.'));
    return root
  }
  if(ingress.mode==='bypass'){
    root.append(el('p','positive','Правила Mihomo не применяются.'));
    return root
  }
  const exact=steps.find(step=>step.state==='match');
  const possible=steps.filter(step=>step.state==='possible');
  const outcome=box('dg-outcome');
  if(!ingress.certain)outcome.append(el('b','warn','Если пакет поступит в Mihomo'));
  if(possible.length){
    const destinations=new Set(possible.map(step=>step.target).filter(Boolean));
    outcome.append(group(el('h3','','Возможные маршруты'),raw(destinations.size,'warn')));
    outcome.append(hint('При неполных данных возможны разные результаты. Какая ветка сработает, зависит от недостающих параметров.'));
  }else if(exact&&!data.truncated){
    outcome.append(el('h3','','Результат в Mihomo'),chain(list(exact.chain).length?exact.chain:[exact.target]));
    if(exact.dynamic)outcome.append(hint('Окончательный сервер выбирается при подключении.'))
  }else if(!data.truncated)outcome.append(hint('Нет данных о маршруте'));
  if(data.truncated)outcome.append(el('p','warn','Часть проверок не показана. Уточните запрос.'));
  root.append(outcome);
  return root
}

function traceList(steps){
  const root=box('box dg-panel'),toggle=el('input'),content=box('dg-steps'),counter=el('small');
  toggle.type='checkbox';toggle.id='diag-all-steps';
  const visible=steps.filter(step=>!['miss','skipped'].includes(step.state));
  const options=wrap('label','flex small dim',toggle,el('span','','Показать все проверки'));
  options.hidden=visible.length===steps.length;
  toggle.checked=!visible.length;
  const pages=box('');
  function draw(index=0){
    const rows=toggle.checked?steps:visible;
    counter.textContent=rows.length+' / '+steps.length;
    content.replaceChildren(...rows.slice(index*perPage,(index+1)*perPage).map(stepNode));
    pages.replaceChildren(pager(rows.length,index,n=>{draw(n);root.scrollIntoView({block:'start'})}));
    pages.hidden=rows.length<=perPage
  }
  toggle.onchange=()=>draw();
  root.append(box('dg-head',group(el('h2','','Проверки правил'),counter),options),content,pages);draw();return root
}


function showRouterRecords(records){
  const dialog=el('dialog');dialog.id='diag-records';
  const title=el('h2','','Записи RouterOS');title.id='diag-records-title';
  dialog.setAttribute('aria-labelledby',title.id);
  const close=button('Закрыть',()=>dialog.close());
  const search=el('input');search.type='text';search.placeholder='Поиск по таблице или параметрам';
  search.setAttribute('aria-label',search.placeholder);
  const found=el('small'),body=box('dg-record-list');
  const controls=box('dg-record-controls',box('dg-head',group(title,found),close),search);
  const lines=records.map((r,i)=>{
    const issues=list(r.problems),state=box(issues.length?'negative':'positive');
    for(const code of issues)state.append(el('div','',messages[code]?.[0]||messages.conflict[0]));
    if(!issues.length)state.append(el('span','','В порядке'));
    const fields=list(r.fields).join(' · ');
    const row=box('dg-record',raw(i+1,'dim'),raw(r.path,'','b'),raw(fields,'dg-expr'),state);
    return {row,key:(r.path+' '+fields).toLowerCase()}
  });
  const filter=()=>{
    const q=search.value.toLowerCase().trim();
    const visible=lines.filter(x=>x.key.includes(q));
    body.replaceChildren(...visible.map(x=>x.row));
    if(!visible.length)body.append(el('div','empty','Совпадений нет'));
    found.textContent=visible.length+' / '+lines.length;
    body.scrollTop=0
  };
  search.oninput=filter;filter();
  dialog.append(box('dialog-card',controls,body));
  dialog.onclose=()=>dialog.remove();
  $('diagnostics').append(dialog);dialog.showModal();close.focus()
}

function configurationCheck(){
  const panel=box('box dg-check');panel.id='diag-check-panel';panel.hidden=true;
  const trigger=btn('diag-check','Проверить конфигурацию',()=>running?stop():start());
  trigger.className='primary';
  const title=el('h2'),stats=group(),progress=el('progress'),rows=box('dg-check-list');
  const summary=box('dg-group',title,stats);summary.setAttribute('role','status');
  progress.max=checks.length;progress.setAttribute('aria-label','Проверка конфигурации');
  const hint=el('small'),note=el('small','warn');note.hidden=true;
  panel.append(box('dg-head',summary,trigger),progress,hint,note,rows);
  let running=false,ticket=0,version,entries=[],finished=0,previous=null;
  function warn(message=''){note.textContent=message;note.hidden=!message}
  function headline(){
    const items=entries.flatMap(r=>r.items);
    const errors=items.filter(i=>i.level==='error').length,warnings=items.filter(i=>i.level==='warn').length;
    title.textContent=running?'Выполняется проверка':errors?'Обнаружены ошибки':warnings?'Есть замечания':'Проверки пройдены';
    title.className=running?'':errors?'negative':warnings?'warn':'positive';
    stats.replaceChildren(raw(finished+' / '+entries.length,'dim'),count('Ошибок',errors),count('Замечаний',warnings));
    progress.value=finished;progress.hidden=!running;
    trigger.textContent=running?'Остановить':'Проверить снова';
    trigger.className=running?'negative':'primary'
  }
  function newRows(stages=checks){
    finished=0;
    entries=stages.map(([id,label],index)=>{
      const status=el('span','dim','В ожидании'),total=el('small');
      const header=wrap('summary','',raw(index+1,'dg-number'),el('b','',label),total,status);
      const node=wrap('details','',header);node.dataset.step=id;
      return {id,status,total,node,items:[]}
    });
    rows.replaceChildren(...entries.map(r=>r.node))
  }
  function display(report){
    running=false;trigger.disabled=false;trigger.className='primary';progress.hidden=true;warn();
    if(!report){
      version=null;entries=[];rows.replaceChildren();stats.replaceChildren();
      title.textContent='Проверка конфигурации';title.className='';
      trigger.textContent='Проверить конфигурацию';
      hint.textContent='Проверка ещё не выполнялась. Будут проверены RouterOS, аварийный режим, DNS, VPN, балансировщики, клиенты, маршруты и конфликты.';
      return
    }
    version={id:report.id,revision:report.revision};
    const legacy=!report.steps.guard;
    newRows(legacy?checks.filter(([id])=>id!=='guard'):checks);
    if(legacy)warn('Этот отчёт не включает аварийный режим RouterOS. Нажмите «Проверить снова».');
    for(const entry of entries){
      entry.items=report.steps[entry.id];result(entry)
    }
    headline();
    const time=raw(clock(report.at,true),'','time');time.dateTime=new Date(report.at).toISOString();
    hint.replaceChildren(el('span','','Последняя проверка'),raw(' · '),time,raw(' · '),
      el('span','',report.pending?'Действующие настройки и черновик':'Действующие настройки'));
    sync()
  }
  function stop(message='Проверка остановлена'){
    ticket++;display(previous);warn(message)
  }
  function sync(){
    if(!version||panel.hidden)return;
    if(version.id!==catalog.active||version.revision!==catalog.revision){
      const changed='Конфигурация изменилась. Повторите проверку.';
      if(running)stop(changed);else warn(changed)
    }
  }
  async function enter(){
    const token=++ticket;
    display(previous);
    try{
      const data=await window.moduleRun('diagnostics','health',{stage:'last'});
      if(ticket!==token)return;
      previous=data.report||null;display(previous)
    }catch(e){if(token===ticket)warn('Не удалось прочитать отчёт проверки')}
  }
  function itemLine(item){
    if(item.code==='nameMatch'||item.code==='nameMismatch'){
      const line=box('dg-finding'),ok=item.code==='nameMatch';
      line.append(el('b','',window.profileFieldLabel(item.name)),el('span',ok?'positive':'negative',messages[item.code][0]));
      line.append(raw(ok?item.detail:item.detail+' → '+(item.actual||'—'),'dim'));
      if(item.binding)line.append(raw(' · '+item.binding,'warn'));
      return line
    }
    // Reports saved before the label change contain the raw group ID.
    const poolText=value=>typeof value==='string'?value.split(' → ').map(v=>
      v==='LOADBALANCE'||v===sharedPoolLabel?window.uiText(sharedPoolLabel):v).join(' → '):value;
    const detail=['matched','routeMismatch','selectorMismatch'].includes(item.code)?poolText(item.detail):item.detail, timed=['vpnOk','poolOk','resolver'].includes(item.code);
    const line=box('dg-finding');
    if(item.code==='checked'&&list(item.records).length){
      const link=wrap('a','dg-record-link',el('span','','Проверено записей'),raw(' · '+item.records.length));
      link.href='#diag-records';link.setAttribute('aria-haspopup','dialog');
      link.onclick=e=>{e.preventDefault();showRouterRecords(item.records)};
      line.append(raw('RouterOS','','b'),link);
      return line
    }
    const label=el('span',item.level==='error'?'negative':item.level==='warn'?'warn':'',
      messages[item.code]?.[0]||messages.unavailable[0]);
    if(item.name)line.append(raw(['selector','selectorMismatch','poolOk','poolError','emptyPool','poolAbsent','fallback'].includes(item.code)?poolText(item.name):item.name,'','b'));
    line.append(label);
    if(detail!==''&&detail!=null){
      if(detail==='draft'||detail==='active')line.append(el('small','',detail==='draft'?'Черновик':'Действующая'));
      else if(timed)line.append(wrap('span','positive',raw(detail+' '),el('span','','мс')));
      else if(item.level==='error'&&typeof detail==='string')line.append(el('span','dim',detail));
      else line.append(raw(detail,'dim'))
    }
    return line
  }
  function result(entry){
    const {id,status,items,node}=entry;
    const problems=items.filter(i=>['error','warn'].includes(i.level));
    const failed=problems.some(i=>i.level==='error');
    const skip=items.every(i=>i.level==='skip');
    status.textContent=failed?'Ошибка':problems.length?'Нужно проверить':skip?'Не требуется':'В порядке';
    status.className=failed?'negative':problems.length?'warn':skip?'dim':'positive';
    const body=box('dg-findings');
    if(id==='router'&&items.some(i=>i.code==='nameMismatch'||i.code==='namesUnavailable')){
      const link=el('a','dg-record-link','Сверить имена в настройках ядра');
      link.href='?tab=core#core-router-check';body.append(link)
    }
    for(const item of problems)body.append(itemLine(item));
    for(const tip of new Set(problems.map(i=>advice[i.code]||advice[id])))body.append(el('p','dg-tip',tip[0]));
    for(const item of items)if(!['warn','error'].includes(item.level))body.append(itemLine(item));
    if(id==='route')body.append(el('small','','Сравниваем текущие правила и решения Mihomo для активных соединений.'));
    entry.done=true;
    node.append(body);
    node.open=!!problems.length;
    if(['vpn','pools'].includes(id)&&!skip)entry.total.replaceChildren(el('span','','Проверено'),raw(' '+items.length));
    finished++
  }
  async function start(){
    if(catalog.read_only||running)return;
    const token=++ticket;
    version={id:catalog.active,revision:catalog.revision};
    const scope={...version,pending:!!catalog.pending};
    running=true;warn();newRows();headline();
    hint.textContent=catalog.pending?'Проверяется действующая конфигурация. Черновик проверяется отдельно на последнем этапе.':
      'Проверяется действующая конфигурация. Изменения не применяются.';
    let run=null,complete=true;
    for(const entry of entries){
      entry.status.textContent='Проверяется';entry.status.className='dg-accent';
      let offset=0;
      try{
        for(;;){
          const res=await window.moduleRun('diagnostics','health',
            {stage:entry.id,offset,collect:entry.id==='router',run},version);
          if(token!==ticket)return;
          if(!Array.isArray(res.items)||!res.items.length)throw Error('Не удалось получить данные');
          run=res.run;
          entry.items.push(...res.items);
          if(res.next==null)break;
          if(res.next<=offset||res.next>=res.total)throw Error('Не удалось получить данные');
          offset=res.next;entry.total.textContent=offset+' / '+res.total;
        }
      }catch(e){
        if(token!==ticket)return;
        if(e.status===401||e.status===403||e.message?.includes('Конфигурация меняется')||e.message?.includes('Конфигурация изменилась')){
          stop(e.message);return
        }
        complete=false;run=null;
        entry.items.push({level:'error',code:'unavailable',detail:e.message})
      }
      result(entry);headline()
    }
    const report={...scope,at:Date.now(),steps:Object.fromEntries(entries.map(e=>[e.id,e.items]))};
    if(complete&&run)try{
      trigger.disabled=true;
      const saved=await window.moduleRun('diagnostics','health',{stage:'finish',run},version);
      if(token!==ticket)return;
      report.at=saved.at;previous=report;display(report);return
    }catch(e){if(token!==ticket)return}
    display(report);warn('Отчёт не сохранён. Предыдущий отчёт остался на роутере.')
  }
  return {panel,sync,enter,leave(){
    ticket++;running=false;version=null;
    document.getElementById('diag-records')?.close()
  }}
}

function mount(root){
  window.panelI18n?.add(words);
  const style=el('style');style.textContent=styleText;document.head.append(style);
  const healthTab=btn('diag-health','Конфигурация',()=>selectMode('health'));
  healthTab.setAttribute('aria-controls','diag-check-panel');
  const traceTab=btn('diag-trace','Трассировщик',()=>selectMode('trace'));
  const monitorTab=btn('diag-monitor','Активные соединения',()=>selectMode('monitor'));
  const speedTab=btn('diag-speed','Скорость',()=>selectMode('speed'));
  const speedPanel=box('stack');speedPanel.id='diag-speed-panel';speedPanel.hidden=true;
  speedTab.setAttribute('aria-controls',speedPanel.id);
  const client=input('client','10.0.0.35'),dest=input('destination','example.org');
  const port=input('port','443',true),srcPort=input('source-port','51820',true);
  const ip=input('ip','203.0.113.8');
  const network=menu('network',[['','Любой'],['tcp','TCP'],['udp','UDP']]);
  const protocol=menu('protocol',[['','Любой'],['bittorrent','BitTorrent'],['other','Другой']]);
  const controls={client,destination:dest,ip,port,network,source_port:srcPort,protocol};
  const sourceField=field('IP клиента',client);
  const protocolField=field('Протокол приложения',protocol);
  const extras=wrap('details','dg-more',el('summary','','Дополнительные поля'),
    box('dg-extra',field('Порт клиента',srcPort),field('IP для домена',ip),protocolField));
  const extraMarker=el('span','dg-active-filters','Используются дополнительные фильтры');
  extras.firstChild.append(extraMarker);
  const help=el('p','dg-help');
  const run=btn('diag-run','Проверить',null);run.type='submit';run.className='primary';
  const pause=btn('diag-pause','Пауза',togglePause),refresh=btn('diag-refresh','Обновить',()=>load());
  const reset=btn('diag-reset','Сбросить',clear);
  const error=el('div','dg-error');error.setAttribute('role','alert');error.hidden=true;
  const form=wrap('form','box dg-wrap dg-form',
    box('dg-fields',sourceField,field('Домен или IP назначения',dest),field('Порт назначения',port),field('Транспорт',network)),
    extras,box('dg-head',help,box('flex wrap dg-commands',reset,pause,refresh,run)),error);
  form.autocomplete='off';
  const stage=box('dg-wrap');stage.id='diag-result';
  const initial=box('box empty',el('p','','Сначала заполните нужные поля или запустите проверку без параметров.'),
    hint('Все поля необязательны. Без параметров показаны возможные пути для всех клиентов.'));
  const traceOut=box('dg-wrap',initial);
  const changed=el('p','warn','Правила изменились после расчёта. Повторите проверку.');changed.hidden=true;
  const monitorOut=box('dg-wrap');monitorOut.hidden=true;
  stage.append(changed,traceOut,monitorOut);
  const tabs=box('segments dg-tabs',healthTab,traceTab,monitorTab,speedTab);
  const modes=box('segments sp-mode');
  modes.id='diag-speed-modes';modes.hidden=true;
  modes.setAttribute('role','group');modes.setAttribute('aria-labelledby',speedTab.id);
  const health=configurationCheck();
  root.replaceChildren(box('dg-wrap',box('dg-toolbar',tabs,modes),health.panel,form,stage,speedPanel));

  let mode='',active=false,monitor=false,paused=false,watching=false,revision,traceRevision;
  let flight=0,request=0,sequence=0,returnTo=null,backupPoll;
  let snapshot=null,selected=null,selectedKey='',pageNo=0;
  const details=box('box dg-panel');details.id='diag-detail';details.hidden=true;
  const summary=group(),stamp=group(),warning=el('div','warn'),notice=el('div','dg-error');
  notice.setAttribute('role','status');
  const blank=el('div','empty');
  const table=el('table','wide dg-table');
  const titles=['Клиент','Назначение','Правило','Маршрут','Трафик','Путь'];
  const header=table.createTHead().insertRow(),body=table.createTBody();
  for(const name of titles){const th=el('th','',name);th.scope='col';header.append(th)}
  const pages=box('');
  const live=box('box dg-panel',box('dg-head',summary,stamp),notice,warning,table,blank,pages);
  monitorOut.append(details,live);
  const values=()=>Object.fromEntries(Object.entries(controls).map(([k,node])=>[k,node.value.trim()]));
  const setValues=q=>{for(const [k,node] of Object.entries(controls))node.value=q[k]||''};
  function showError(text=''){
    error.hidden=!text;error.textContent=text
  }
  function markExtras(){extraMarker.hidden=!(srcPort.value||ip.value||(!monitor&&protocol.value))}
  function validate(q){
    showError();
    const bad=(input,text)=>{
      if(extras.contains(input))extras.open=true;
      showError(text);return false
    };
    if(q.client&&!addressMatch(q.client,monitor))return bad(client,monitor?
      'Введите IP клиента или сеть в формате CIDR.':'Укажите IP без маски или оставьте поле пустым.');
    for(const k of ['port','source_port']){
      if(q[k]&&(!/^\d+$/.test(q[k])||+q[k]<1||+q[k]>65535))return bad(controls[k],'Номер порта должен быть от 1 до 65535.')
    }
    if(q.ip&&!ipBytes(q.ip))return bad(ip,'Проверьте IP назначения.');
    if(q.ip&&q.destination&&ipBytes(q.destination))return bad(ip,'Дополнительный IP можно задать только для домена.');
    if(q.destination&&!ipBytes(q.destination)&&/[\s:/\\@?#]/.test(q.destination))
      return bad(dest,'Укажите домен или IP без схемы, пути и порта.');
    return true
  }
  async function trace(fromFlow=false){
    const q=values();
    if(!validate(q))return;
    const token=++flight,current=revision;
    run.disabled=true;traceOut.replaceChildren(hint('Расчёт…'));changed.hidden=true;
    try{
      const data=await window.moduleRun('diagnostics','trace',q);
      if(flight!==token)return;
      if(!data||data.ok===false)throw Error(data?.message||'Не удалось получить данные');
      traceRevision=current;changed.hidden=current===revision;
      traceOut.replaceChildren(traceSummary(data,q,fromFlow));
      if(list(data.steps).length)traceOut.append(traceList(data.steps))
    }catch(e){
      if(flight===token){traceOut.replaceChildren();showError(e.message||'Не удалось получить данные')}
    }finally{if(flight===token)run.disabled=false}
  }

  function detailView(row,isMissing){
    const close=button('Закрыть',()=>{
      selected=null;selectedKey='';draw();
    });
    const traceFlow=button('Проверить в трассировщике',()=>{
      returnTo={filters:values(),open:extras.open,page:pageNo};
      const protocol=String(row.protocol||'').toLowerCase();
      const net=String(row.network||'').toLowerCase();
      const q={client:row.source,destination:row.host||row.ip,ip:row.host&&row.ip&&!ipBytes(row.host)?row.ip:'',
        port:row.port,source_port:row.source_port,network:['tcp','udp'].includes(net)?net:'',
        protocol:protocol==='bittorrent'?protocol:''};
      setValues(q);extras.open=!!(q.source_port||q.ip||q.protocol);
      selectMode('trace',true);trace(true);form.scrollIntoView({block:'start'})
    });
    traceFlow.className='primary';
    const actions=group(traceFlow,close);
    details.replaceChildren(box('dg-head',el('h2','','Путь соединения'),actions));
    if(isMissing)details.append(el('div','warn','В последнем снимке этого соединения нет. Показаны последние полученные данные.'));
    details.append(meta([
      ['Клиент',address(row.source,row.source_port)],['Назначение',destination(row)],['Начало',clock(row.start,true)],
      ['Транспорт',[row.network?.toUpperCase(),row.protocol].filter(Boolean).join(' · ')],
      ['Вход',row.inbound],['Сценарий',scenarioLink(row)],['DNS',row.dns_mode]
    ]));
    const path=list(row.path);
    details.append(el('h3','','Сработавшие правила'));
    if(path.length){
      const events=box('');
      for(const rule of path){
        const node=box('dg-event',condition(rule));
        if(rule.kind==='SubRules'&&rule.scenario)node.append(scenarioLink(rule));
        else if(rule.target)node.append(chain([rule.target_label||rule.target]));
        events.append(node)
      }
      details.append(events)
    }else if(row.rule)details.append(box('dg-event',condition({kind:row.rule,payload:row.payload})));
    if(row.path_truncated||!path.length)details.append(hint('Ядро не передало полный путь правил.'));
    details.append(el('h3','','Маршрут'));
    if(list(row.chain).length)details.append(chain(row.chain));
    else{
      if(row.route)details.append(routeNode(row.route));
      details.append(hint('Ядро не передало цепочку выходов.'))
    }
    const traffic=group();traffic.className+=' dg-detail-traffic';details.append(traffic);
    details.hidden=false
  }

  function updateDetail(){
    details.hidden=!selected;
    if(!selected){details.replaceChildren();details._signature='';return}
    const current=snapshot?.rows.find(r=>eId(r)===selectedKey);
    if(current)selected=current;
    const {upload,download,...fixed}=selected;
    const signature=JSON.stringify([fixed,!!current]);
    if(signature!==details._signature){
      details._signature=signature;
      detailView(selected,!current)
    }
    const traffic=details.querySelector('.dg-detail-traffic');
    traffic.replaceChildren(wrap('span','dg-counter',el('small','','Принято'),el('b','receive',size(download))),
      wrap('span','dg-counter',el('small','','Отправлено'),el('b','send',size(upload))))
  }
  function toggleDetails(id){
    if(selectedKey===id){selected=null;selectedKey='';draw();return}
    const row=snapshot?.rows.find(r=>eId(r)===id);
    if(!row)return;
    selected=row;selectedKey=id;draw();
    details.scrollIntoView({block:'nearest'});
  }
  function entry(row,id){
    const tr=el('tr');tr.dataset.flow=id;
    const [src,target,rule,exit,bytes,tools]=titles.map((title,i)=>{
      const td=tr.insertCell();
      if(i<titles.length-1)td.append(el('span','dg-mobile',title));
      return td
    });
    src.append(raw(address(row.source,row.source_port),'dg-source'),raw([row.network?.toUpperCase(),clock(row.start)].filter(Boolean).join(' · '),'','small'));
    target.append(destination(row));
    const hit=list(row.path).at(-1);
    const caption=[hit?.index?'№ '+hit.index:'',hit?.kind||row.rule].filter(Boolean).join(' ');
    const ref=reference(hit),name=ref?.name||hit?.rule_name;
    const kind=raw(caption,'dg-kind');
    if(hit?.rule_uid)kind.title='ID · '+hit.rule_uid;
    rule.append(name?kind:ruleLink(hit,caption,kind));
    // Long expressions remain available in the connection path. When the
    // current catalogue cannot prove ownership, offer no guessed editor link.
    const logic=compactCondition(hit);
    const term=name||logic||hit?.payload||(!hit?row.payload:'');
    if(name)rule.append(ruleLink(hit,name,ref?.preset?el('small','',name):raw(name,'','small'),ref));
    else if(term)rule.append(logic?el('small','',logic):raw(term,'','small'));
    const hops=list(row.chain);
    exit.append(routeNode(hops.at(-1)||row.route));
    if(row.scenario)exit.append(scenarioLink(row,'','small'));
    const down=el('span','dg-bytes receive'),up=el('span','dg-bytes send');
    bytes.append(down,up);
    const open=button('Путь',()=>toggleDetails(id));open.setAttribute('aria-controls',details.id);tools.append(open);
    tr.live={open,down,up};
    return tr
  }
  function paintRows(rows){
    // Leave focused buttons in place when only the byte counts have changed.
    const reuse=new Map(Array.from(body.rows,tr=>[tr.dataset.flow,tr]));
    const lines=rows.map(row=>{
      const id=eId(row);
      const {download,upload,...fixed}=row;
      const signature=JSON.stringify([catalog.active,catalog.revision,catalog.pending,fixed]);
      let tr=reuse.get(id);
      if(!tr||tr._signature!==signature){
        tr=entry(row,id);tr._signature=signature
      }
      const {open,down,up}=tr.live;
      if(tr._download!==download||!down.textContent){down.textContent='↓ '+size(download);tr._download=download}
      if(tr._upload!==upload||!up.textContent){up.textContent='↑ '+size(upload);tr._upload=upload}
      tr.classList.toggle('dg-current',selectedKey===id);
      open.setAttribute('aria-pressed',String(selectedKey===id));
      return tr
    });
    const wanted=new Set(lines);
    for(const tr of reuse.values())if(!wanted.has(tr))tr.remove();
    lines.forEach((tr,i)=>{if(body.rows[i]!==tr)body.insertBefore(tr,body.rows[i]||null)})
  }
  function draw(){
    const q=values(),valid=validate(q);
    const rows=snapshot?.rows||[];
    const filtered=valid?filterRows(rows,q):[];
    const total=filtered.length;
    pageNo=Math.max(0,Math.min(pageNo,Math.ceil(total/perPage)-1));
    const start=pageNo*perPage;
    const pageRows=filtered.slice(start,start+perPage);
    summary.replaceChildren(count('В ядре',snapshot?.total),count('Найдено',snapshot?total:undefined));
    if(snapshot?.truncated)summary.append(count('В выборке',rows.length));
    stamp.replaceChildren();
    if(paused)stamp.append(pill('На паузе','warn'));
    if(snapshot)stamp.append(wrap('span','dg-counter',el('small','','Снимок'),raw(clock(snapshot.at))));
    warning.hidden=!snapshot?.truncated;
    warning.textContent=warning.hidden?'':'Выборка неполная. Фильтры применены к полученным соединениям.';
    blank.hidden=!valid||pageRows.length>0||(!snapshot&&!notice.hidden);
    blank.textContent=!snapshot?'Данные обновляются…':rows.length?'Совпадений нет':'Нет активных соединений';
    table.hidden=!pageRows.length;
    pages.hidden=total<=perPage;
    const bounds=total+'-'+pageNo;
    if(pages.dataset.bounds!==bounds){
      pages.dataset.bounds=bounds;
      pages.replaceChildren(pager(total,pageNo,n=>{pageNo=n;draw();live.scrollIntoView({block:'start'})}))
    }
    updateDetail();paintRows(pageRows);
    pause.disabled=!snapshot&&!paused;
    pause.textContent=paused?'Продолжить':'Пауза';
    pause.setAttribute('aria-pressed',String(paused));
  }
  function receive(data){
    if(!data||data.error||data.ok===false||!Array.isArray(data.rows)){
      notice.replaceChildren(el('span','',data?.error||data?.message||'Не удалось получить данные'));
      if(snapshot)notice.append(' ',el('span','','Показана последняя полученная выборка.'));
      notice.hidden=false
    }else{
      notice.hidden=true;
      const rows=data.rows.slice().sort((a,b)=>startTime(b.start)-startTime(a.start)||eId(a).localeCompare(eId(b)));
      snapshot={rows,total:data.total??rows.length,at:Date.now(),truncated:!!data.truncated||data.total>rows.length};
    }
    draw()
  }
  async function load(){
    if(!active||!monitor||document.hidden||refresh.disabled)return;
    const ticket=++request,before=sequence;
    refresh.disabled=true;
    try{
      const data=await window.moduleRun('diagnostics','connections',{});
      if(request===ticket&&sequence===before)receive(data)
    }catch(e){if(request===ticket&&sequence===before)receive({error:e.message})}
    finally{if(request===ticket)refresh.disabled=false}
  }
  function subscribe(){
    const next=active&&monitor&&!paused&&!document.hidden;
    if(next===watching)return;
    watching=next;
    window.dispatchEvent(new CustomEvent('uvpnc-monitor',{detail:watching}));
    if(watching){
      load();
      backupPoll=setInterval(()=>{
        if(watching&&(!snapshot||Date.now()-snapshot.at>=5000))load()
      },5000)
    }else{
      clearInterval(backupPoll);
      request++;refresh.disabled=false
    }
  }
  function togglePause(){
    paused=!paused;
    subscribe();draw()
  }
  function clear(){
    setValues({});extras.open=false;showError();markExtras();
    selected=null;selectedKey='';pageNo=0;returnTo=null;
    if(monitor)draw();else clearTrace();
    client.focus()
  }
  function clearTrace(){
    flight++;traceRevision=undefined;run.disabled=false;
    traceOut.replaceChildren(initial);changed.hidden=true;
  }
  function selectMode(next,fromFlow=false){
    if(mode===next)return;
    const url=new URL(location.href);
    if(next==='health')url.searchParams.delete('view');
    else url.searchParams.set('view',next);
    history.replaceState(history.state,'',url);
    switchMode(next,fromFlow);
    if(next==='speed')window.renderSpeed?.(catalog)
  }
  function switchMode(next,fromFlow=false){
    if(mode==='health'&&next!==mode)health.leave();
    mode=next;monitor=mode==='monitor';showError();
    healthTab.setAttribute('aria-pressed',String(mode==='health'));
    health.panel.hidden=mode!=='health';
    if(mode==='health')health.enter();
    form.hidden=stage.hidden=mode==='speed'||mode==='health';
    modes.hidden=speedPanel.hidden=mode!=='speed';
    speedTab.setAttribute('aria-pressed',String(mode==='speed'));
    if(monitor&&returnTo){
      setValues(returnTo.filters);extras.open=returnTo.open;pageNo=returnTo.page;returnTo=null;
    }else if(monitor){selected=null;selectedKey='';pageNo=0}
    markExtras();
    traceTab.setAttribute('aria-pressed',String(mode==='trace'));
    monitorTab.setAttribute('aria-pressed',String(monitor));
    sourceField.firstChild.textContent=monitor?'IP клиента или сеть':'IP клиента';
    client.placeholder=monitor?'10.0.0.0/24':'10.0.0.35';
    protocolField.hidden=monitor;
    traceOut.hidden=run.hidden=monitor;
    monitorOut.hidden=pause.hidden=refresh.hidden=!monitor;
    help.textContent=monitor?'Только соединения, которые видит Mihomo. Все заполненные фильтры действуют одновременно.':
      'Трафик к адресату не отправляется. Для проверки IP-правил укажите IP домена в дополнительных полях.';
    if(monitor){clearTrace();draw()}else if(!fromFlow)clearTrace();
    changed.hidden=true;
    subscribe();
    if(active)queueMicrotask(syncStream)
  }
  form.addEventListener('input',()=>{
    markExtras();
    if(monitor){pageNo=0;selected=null;selectedKey='';draw()}
    else {clearTrace();showError()}
  });
  form.onsubmit=e=>{e.preventDefault();if(monitor)load();else trace()};
  window.addEventListener('uvpnc-diagnostics',e=>{
    if(!watching||document.hidden)return;
    sequence++;
    receive(e.detail)
  });
  document.addEventListener('visibilitychange',subscribe);
  window.addEventListener('pagehide',()=>{active=false;subscribe()});
  notice.hidden=true;
  return (state,page)=>{
    if(!active&&page!=='diagnostics')return;
    active=page==='diagnostics';
    revision=state.revision;
    healthTab.hidden=!!state.read_only;
    health.sync();
    changed.hidden=!active||mode!=='trace'||traceRevision==null||traceRevision===revision;
    if(!active){
      if(mode==='health'){health.leave();mode='';health.panel.hidden=true}
      request++;refresh.disabled=false;
      selected=null;selectedKey='';snapshot=null;notice.hidden=true;paused=false;pageNo=0;returnTo=null;
      body.replaceChildren();updateDetail();clearTrace()
    }
    if(active&&requestedClient){
      setValues({client:requestedClient});requestedClient='';
      extras.open=false;paused=false;returnTo=null;
      switchMode('monitor');return
    }
    if(active){
      const view=new URLSearchParams(location.search).get('view');
      const target=['speed','trace','monitor'].includes(view)?view:state.read_only?'trace':'health';
      if(mode!==target)switchMode(target);
      if(target==='speed')window.renderSpeed?.(state)
    }
    if(active&&monitor&&!snapshot)draw();
    subscribe()
  }
}
let instance,requestedClient='';
window.showClientConnections=address=>{
  if(!ipBytes(address))return;
  // Do not put a device address or any existing monitor filters in history.
  requestedClient=address;
  history.pushState(null,'','?tab=diagnostics&view=monitor');route()
};
window.renderDiagnostics=(state,page)=>{
  catalog=state;
  if(!instance&&page==='diagnostics'){
    const root=document.getElementById('diagnostics');
    if(root)instance=mount(root)
  }
  instance?.(state,page)
};
})();
