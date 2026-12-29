# Совместимость с Mihomo · UvpnC 0.93b Fix 1

Результаты ниже зафиксированы до исправлений. [Повторная проверка ARMv7 и ARM64, внесённые изменения и причины отказов](MIHOMO-COMPAT-FIX.md).

Сверка от 29 декабря 2026 года. Основа — [0.93b Fix 1](https://github.com/golddragon1986-cyber/universal-vpn-core/tree/60f8358d4970480336b4305032142d10e9fe6d4d) и Mihomo v1.19.36 с патчами проекта, ARMv7 Full. Проверка повторена на панели с локальной правкой WireGuard `e60b5dcbe`.

## Выводы

Среди 90 парных проверок ядро приняло 42 варианта, которые отклонила штатная панель. Два из них теперь проходят после исправления [импорта WireGuard](WARP-IMPORT.md). Из остальных 40 расхождений 12 относятся к пяти группам ошибок импортёра. Остальные расхождения требуют раздельной оценки ограничений продукта и строгости проверки.

| Проверки | Обе стороны приняли | Только ядро приняло | Обе стороны отклонили |
|---|---:|---:|---:|
| Подключения | 32 | 24 | 7 |
| Правила | 4 | 12 | 0 |
| DNS | 5 | 6 | 0 |

## Приоритеты

### WireGuard и AmneziaWG

Панель требовала адрес и порт в корне даже для списка peers. Новая проверка обходит все пиры, сохраняет их сети, ключи и reserved. Общий keepalive переносится на уровень интерфейса. Контрольная проверка охватила полную и краткую формы, сохранение и перезапуск.

[Документация](https://wiki.metacubex.one/ru/config/proxies/wg/) · [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L226) · Тесты `wgfull`, `wgawg`

### JSON распознаётся как Xray

При наличии protocol JSON-объект обрабатывается как Xray даже внутри proxies. Одинаковые SSR и Hysteria с protocol проходят в YAML. Hysteria без protocol проходит и в JSON. Сначала учитывать контейнер proxies и ключ type. Отдельно проверить одиночный outbound Xray и массив со смешанными записями.

[Документация](https://wiki.metacubex.one/ru/config/proxies/ssr/) · [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L1015) · Тесты `ssr`, `ssryaml`, `hy1json`, `hy1yaml`, `hy1base`

### Диапазон вместо одиночного порта

Обязательный port в общей проверке и форме исключает Mieru с port-range и оба поколения Hysteria с ports. Для Mieru одновременное задание port и port-range отвергает само ядро. Валидировать допустимые варианты по протоколу. Не подставлять фиктивный порт. Исправить одинаково импорт и форму редактирования.

[Документация](https://wiki.metacubex.one/ru/config/proxies/mieru/) · [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L226) · Тесты `mport`, `mrange`, `mboth`, `hyrange`, `hy1range`

### VMess предлагает недоступные транспорты

Редактор перечисляет mkcp и mekya и содержит их настройки. Оба транспорта отклоняет общий валидатор до передачи узла в ядро. Вынести допустимые транспорты в общую схему для импорта и редактора. Проверить перенос вложенных параметров.

[Документация](https://wiki.metacubex.one/ru/config/proxies/vmess/) · [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L247) · Тесты `vmbase`, `vmkcp`, `vmkcpyaml`, `vmmekya`

### Hysteria2 не принимает Gecko

Ядро принимает gecko с паролем. В списке формы и в проверке доступны только пустое значение и salamander. Согласовать значения с ядром. Проверять обязательный пароль и размеры пакетов.

[Документация](https://wiki.metacubex.one/ru/config/proxies/hysteria2/) · [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L295) · Тесты `hybase`, `hygecko`, `hy2geckoyaml`, `hybad`

### Trojan REALITY требует лишний tls

Входные данные отличаются флагом tls. Без него JSON и YAML отклоняются панелью. Для Trojan ядро уже использует TLS. Сделать проверку зависимой от протокола и валидировать параметры REALITY отдельно. Проверить также конвертер URI.

[Документация](https://wiki.metacubex.one/ru/config/proxies/trojan/) · [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L247) · Тесты `trreality`, `trreal2`, `trrealyaml`

### HTTP и SOCKS5 могут терять SNI

В HTTP форма и конвертер используют servername, а HttpOption читает sni. В Socks5Option нет отдельного SNI, при старте TLS берётся Server. Для обеих форм найден alpn без прямого поля в этих структурах. Проверить сохранённый JSON и фактическое имя при TLS на собственном стенде с разными именами сервера и сертификата. Не отключать проверку сертификатов.

[Документация](https://wiki.metacubex.one/ru/config/proxies/http/) · [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L472) · Тесты `httpheaders`, `http`, `socks5`

### Поля, которые обе стороны пропускают

Проверки пропускают смешанные поля TUIC, конфликт лимитов TrustTunnel, ShadowQUIC без пользователя и AnyTLS с reality-opts. Для AnyTLS документация прямо исключает REALITY. Проверить применение параметров и добавить предупреждения об игнорируемых или несовместимых сочетаниях.

[Документация](https://wiki.metacubex.one/ru/config/proxies/tuic/) · [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L294) · Тесты `tuicboth`, `trustboth`, `shadowuser`, `anyreal`

### Sudoku и версии параметров

В форме есть padding-min и padding-max. В Go-структуре этой версии найден padding-rate. Документация также описывает server-key, udp-mode и вложенный httpmask. Сверить декодер на разных версиях ядра. Сохранение JSON само по себе не подтверждает работу опции.

[Документация](https://wiki.metacubex.one/ru/config/proxies/sudoku/) · [Код](https://github.com/MetaCubeX/mihomo/blob/d3dadabf36a8bc9b957f3b023e2b41d47cc17cd0/adapter/outbound/sudoku.go#L50) · Тесты `sudokumask`

### Редактор правил поддерживает подмножество

Отклонены 12 из 16 проверенных условий. Особенно заметны DOMAIN-WILDCARD и допустимое выражение DOMAIN-REGEX с квантификатором через запятую. Условия процессов на RouterOS и сети /0 требуют отдельной оценки области действия. Сначала проверить импорт выражений с запятой и синтаксис масок доменов. Ограничения экспорта в RouterOS проверять отдельно от правил Mihomo.

[Документация](https://wiki.metacubex.one/ru/config/rules/) · [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/network/policy.rs#L333) · Тесты `dwild`, `dsregcomma`, `ipsuffix`, `dscp`, `inport`, `inname`, `inuser`, `intype`, `proc`, `uid`, `ipall`, `ipv6all`

### Ограничения локальной DNS-группы

Не приняты DoQ, DoH с #h3 или собственным путём, system, rcode и частный IP. Сценарные группы и локальные зоны имеют другие правила. Показывать поддерживаемые схемы на форме. Сохранить изоляцию локальных адресов и контроль маршрута.

[Документация](https://wiki.metacubex.one/ru/config/dns/type/) · [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/network/dns.rs#L205) · Тесты `dnsdoq`, `dnsh3`, `dnsprivate`, `dnsrcode`, `dnssystem`, `dnslocal`

### Сборка и безопасный импорт

Naive исключён флагом сборки. Панель сознательно фильтрует ссылки на другие узлы, системные метки и служебные направления. Импорт списка подключений не равен загрузке всей конфигурации Mihomo. Отличать неподдерживаемый модуль, ограничение безопасности и ошибку формата. Не снимать ограничения общим разрешением всех полей.

[Документация](https://wiki.metacubex.one/ru/config/proxies/naive/) · [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L81) · Тесты `naive`, `httpchain`, `tunnelmeta`, `direct`, `dns`, `rematch`

## Метод и границы

В [карте сайта](https://wiki.metacubex.one/sitemap.xml) 110 путей на каждом из трёх языков. Для проверки выбрана [русская версия](https://wiki.metacubex.one/ru/). Все 110 HTML-страниц загружены и разобраны. Сопоставлены разделы, параметры примеров и 347 путей полей в 24 формах. Наличие поля в структуре Go проверено на верхнем уровне. Вложенные параметры и обработчики могут иметь собственные правила.

В изолированном QEMU без внешней сетевой карты для каждой пробы запускался `mihomo -t` с отдельной конфигурацией. В панели тот же узел поступал в `vpn/import` без добавления в пул. Для правил и локальных DNS-групп проверялось сохранение в черновик через `network/upsert` с отменой. Критерии — успешный разбор конфигурации ядром и HTTP 200 панели. Они не подтверждают передачу данных или применение всех параметров. Для WG дополнительно проверены перезапуск и повторное открытие формы. Ключи и учётные данные синтетические.

Приоритет исправлений — разделять Xray и Mihomo по структуре, затем согласовать порт и транспорт между формой и валидатором. Сохранить действующие проверки для системных параметров RouterOS, слушателей, команд и путей к файлам. Серверные режимы, инструкции yq и настройки сторонних клиентов не тестировались как функции панели.

## Реестр проверок

| ID | Условие | Ядро | Fix 1 | С правкой WG | Оценка |
|---|---|---|---|---|---|
| wgflat | wireguard · Один пир на верхнем уровне | Принято | Принято | Принято | Принято |
| wgfull | wireguard · Один пир в peers без внешнего port | Принято | Отказ | Принято | Исправлено в ветке |
| wgawg | wireguard · AmneziaWG с peers и keepalive внутри пира | Принято | Отказ | Принято | Исправлено в ветке |
| mport | mieru · Один порт TCP | Принято | Принято | Принято | Принято |
| mrange | mieru · Только port-range | Принято | Отказ | Отказ | Ошибка импорта |
| mboth | mieru · Одновременно port и port-range | Отказ | Отказ | Отказ | Отрицательный тест |
| mnoauth | mieru · Отсутствует username | Отказ | Отказ | Отказ | Отрицательный тест |
| hybase | hysteria2 · Обычный порт | Принято | Принято | Принято | Принято |
| hyrange | hysteria2 · Только ports | Принято | Отказ | Отказ | Ошибка импорта |
| hyhop | hysteria2 · Диапазон hop-interval при наличии port | Принято | Принято | Принято | Принято |
| hygecko | hysteria2 · obfs=gecko | Принято | Отказ | Отказ | Ошибка импорта |
| hybad | hysteria2 · Несуществующее значение obfs | Отказ | Отказ | Отказ | Отрицательный тест |
| hy1range | hysteria · Только ports, без protocol | Принято | Отказ | Отказ | Ошибка импорта |
| vmbase | vmess · Базовый VMess | Принято | Принято | Принято | Принято |
| vmkcp | vmess · network=mkcp | Принято | Отказ | Отказ | Ошибка импорта |
| vmmekya | vmess · network=mekya | Принято | Отказ | Отказ | Ошибка импорта |
| vmauth | vmess · Текст вместо UUID | Принято | Отказ | Отказ | Более строгая проверка |
| vlbase | vless · Базовый VLESS | Принято | Принято | Принято | Принято |
| vltext | vless · Текст вместо UUID | Принято | Отказ | Отказ | Более строгая проверка |
| vlxhttp | vless · XHTTP auto | Принято | Принято | Принято | Принято |
| vltls | vless · TLS и отключённый ECH | Принято | Принято | Принято | Принято |
| trojan | trojan · gRPC | Принято | Принято | Принято | Принято |
| trreality | trojan · REALITY без tls | Принято | Отказ | Отказ | Ошибка импорта |
| snell6 | snell · v6, короткий PSK | Отказ | Отказ | Отказ | Отрицательный тест |
| shadowquic | shadowquic · Логин, пароль и SNI | Принято | Принято | Принято | Принято |
| shadowuser | shadowquic · Без username | Принято | Принято | Принято | Требует проверки |
| trust | trusttunnel · Логин и пароль | Принято | Принято | Принято | Принято |
| trustboth | trusttunnel · max-connections вместе с max-streams | Принято | Принято | Принято | Требует проверки |
| anytls | anytls · idle-session-timeout | Принято | Принято | Принято | Принято |
| socks5 | socks5 · UDP | Принято | Принято | Принято | Принято |
| http | http · Логин и пароль | Принято | Принято | Принято | Принято |
| ss | ss · AES-128-GCM | Принято | Принято | Принято | Принято |
| ssbad | ss · Несуществующий шифр | Отказ | Отказ | Отказ | Отрицательный тест |
| ssr | ssr · protocol=origin в JSON | Принято | Отказ | Отказ | Ошибка импорта |
| ssh | ssh · Логин и пароль | Принято | Принято | Принято | Принято |
| tuic4 | tuic · Только token | Принято | Принято | Принято | Принято |
| tuic5 | tuic · UUID и пароль | Принято | Принято | Принято | Принято |
| tuicboth | tuic · token одновременно с UUID и паролем | Принято | Принято | Принято | Требует проверки |
| naive | naive · Сборка no_naive | Отказ | Отказ | Отказ | Ограничение |
| tunnelmeta | http · Указан routing-mark | Принято | Отказ | Отказ | Ограничение |
| direct | direct · Служебное направление direct | Принято | Отказ | Отказ | Ограничение |
| dns | dns · Служебное направление dns | Принято | Отказ | Отказ | Ограничение |
| rematch | rematch · Повторный выбор маршрута | Принято | Отказ | Отказ | Ограничение |
| sudokumask | sudoku · Вложенный объект httpmask | Принято | Принято | Принято | Принято |
| wgmissing | wireguard · Нет allowed-ips внутри peers | Отказ | Отказ | Отказ | Отрицательный тест |
| wgdup | wireguard · Разные пиры с одинаковой сетью | Принято | Отказ | Отказ | Более строгая проверка |
| ssryaml | ssr · protocol=origin в YAML | Принято | Принято | Принято | Принято |
| hy1json | hysteria · protocol=udp в JSON | Принято | Отказ | Отказ | Ошибка импорта |
| hy1yaml | hysteria · protocol=udp в YAML | Принято | Принято | Принято | Принято |
| hy1base | hysteria · Без protocol | Принято | Принято | Принято | Принято |
| snell6ok | snell · v6, допустимая длина PSK | Принято | Принято | Принято | Принято |
| trreal2 | trojan · REALITY c tls=true | Принято | Принято | Принято | Принято |
| trrealyaml | trojan · REALITY без tls | Принято | Отказ | Отказ | Ошибка импорта |
| hy2geckoyaml | hysteria2 · obfs=gecko | Принято | Отказ | Отказ | Ошибка импорта |
| vmkcpyaml | vmess · network=mkcp | Принято | Отказ | Отказ | Ошибка импорта |
| ssplain | ss · AES-128-CTR вне списка формы | Принято | Принято | Принято | Принято |
| httpheaders | http · headers и sni явно в JSON | Принято | Принято | Принято | Принято |
| httpchain | http · dialer-proxy=DIRECT | Принято | Отказ | Отказ | Ограничение |
| trustnoauth | trusttunnel · Без учётных данных | Принято | Принято | Принято | Требует проверки |
| sshpass | ssh · Логин без пароля и без ключа, есть только passphrase | Принято | Отказ | Отказ | Более строгая проверка |
| anyreal | anytls · AnyTLS с reality-opts | Принято | Принято | Принято | Требует проверки |
| tuicbad | tuic · Строка invalid вместо UUID | Принято | Отказ | Отказ | Более строгая проверка |
| gost | gost-relay · GOST Relay с логином и паролем | Принято | Принято | Принято | Принято |
| domain | DOMAIN,example.test | Принято | Принято | Принято | Принято |
| dwild | DOMAIN-WILDCARD,*.example.test | Принято | Отказ | Отказ | Пробел покрытия |
| dsuffix | DOMAIN-SUFFIX,example.test | Принято | Принято | Принято | Принято |
| dsregex | DOMAIN-REGEX,^a[0-9]+[.]example[.]test$ | Принято | Принято | Принято | Принято |
| dsregcomma | DOMAIN-REGEX,^a[0-9]{1,3}[.]test$ | Принято | Отказ | Отказ | Пробел покрытия |
| ipsuffix | IP-SUFFIX,192.0.2.1/8 | Принято | Отказ | Отказ | Пробел покрытия |
| port | DST-PORT,443 | Принято | Принято | Принято | Принято |
| dscp | DSCP,46 | Принято | Отказ | Отказ | Пробел покрытия |
| inport | IN-PORT,1080 | Принято | Отказ | Отказ | Ограничение |
| inname | IN-NAME,test | Принято | Отказ | Отказ | Ограничение |
| inuser | IN-USER,test | Принято | Отказ | Отказ | Ограничение |
| intype | IN-TYPE,HTTP | Принято | Отказ | Отказ | Ограничение |
| uid | UID,1001 | Принято | Отказ | Отказ | Ограничение |
| proc | PROCESS-NAME,sample | Принято | Отказ | Отказ | Ограничение |
| ipv6all | IP-CIDR6,::/0 | Принято | Отказ | Отказ | Ограничение |
| ipall | IP-CIDR,0.0.0.0/0 | Принято | Отказ | Отказ | Ограничение |
| dnsudp | 1.1.1.1 | Принято | Принято | Принято | Принято |
| dnstcp | tcp://1.1.1.1 | Принято | Принято | Принято | Принято |
| dnsdot | tls://dns.example.org | Принято | Принято | Принято | Принято |
| dnsdoh | https://dns.example.org/dns-query | Принято | Принято | Принято | Принято |
| dnsprivate | https://dns.example.org/custom | Принято | Отказ | Отказ | Пробел покрытия |
| dnsh3 | https://dns.example.org/dns-query#h3 | Принято | Отказ | Отказ | Пробел покрытия |
| dnsdoq | quic://dns.example.org | Принято | Отказ | Отказ | Пробел покрытия |
| dnsv6 | [2606:4700:4700::1111]:53 | Принято | Принято | Принято | Принято |
| dnslocal | 192.168.1.1 | Принято | Отказ | Отказ | Ограничение |
| dnsrcode | rcode://name_error | Принято | Отказ | Отказ | Пробел покрытия |
| dnssystem | system | Принято | Отказ | Отказ | Пробел покрытия |

## Карта документации

| Страница | Оценка | Граница проверки |
|---|---|---|
| [ru/](https://wiki.metacubex.one/ru/) | Справка | Вводная или навигационная страница. Отдельный параметр в панели не требуется. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/BUILD-0.93b.md) |
| [api](https://wiki.metacubex.one/ru/api/) | Частично | Применение через /configs, проверка DNS через /dns/query, список соединений и трафик. Панель также использует собственные методы /connections/uvpnc-*. Штатное ядро без патчей нельзя считать взаимозаменяемым. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/apply.rs#L6) |
| [config](https://wiki.metacubex.one/ru/config/) | Обзор | Панель формирует конфигурацию из доверенной основы, настроек сценария и пользовательских модулей. Диалог импорта соединений не переносит весь YAML. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/native.rs) |
| [config/dns](https://wiki.metacubex.one/ru/config/dns/) | Частично | Есть redir-host, FakeIP, общие и сценарные группы, локальные зоны. Параметры кеша, fallback-filter, суффиксы запросов и правила доступны не полностью. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/network/dns.rs#L573) |
| [config/dns/diagram](https://wiki.metacubex.one/ru/config/dns/diagram/) | Частично | Цепочка дополняется перехватом DNS в RouterOS и правилами клиентов. Обновлятор GitHub использует системное разрешение имён с проверкой публичных IP. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/components/github/dns.rs) |
| [config/dns/hosts](https://wiki.metacubex.one/ru/config/dns/hosts/) | Частично | В панели доступны точное имя и список IP. Алиасы и маски из произвольного hosts требуют дополнительного сопоставления. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/network/dns.rs#L597) |
| [config/dns/type](https://wiki.metacubex.one/ru/config/dns/type/) | Пробел | В локальной группе проходят UDP, TCP, DoT, стандартный DoH и IPv6. Не прошли DoQ, #h3, свой путь DoH, частный IP, system и rcode. Для сценария есть отдельные исключения. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/network/dns.rs#L205) |
| [config/experimental](https://wiki.metacubex.one/ru/config/experimental/) | Ограничение | Для параметров QUIC и преобразования IP4P нет общего редактора experimental. Проверять отдельно на уровне сборки. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/bootstrap.rs) |
| [config/general](https://wiki.metacubex.one/ru/config/general/) | Частично | Контроллер привязан к loopback, режим rule и параметры TUN задаёт шаблон. Произвольные параметры внешнего UI и контроллера из подписок не загружаются. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/bootstrap.rs) |
| [config/inbound](https://wiki.metacubex.one/ru/config/inbound/) | Ограничение | Готовый образ управляет входящими соединениями. Универсальный импорт серверной части отсутствует. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/tcp_ingress.rs) |
| [config/inbound/listeners](https://wiki.metacubex.one/ru/config/inbound/listeners/) | Ограничение | Серверная сторона. Параметры listeners не входят в импорт исходящих подключений. Самостоятельный запуск этого слушателя не проверялся. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L81) |
| [config/inbound/listeners/anytls](https://wiki.metacubex.one/ru/config/inbound/listeners/anytls/) | Ограничение | Серверная сторона. Параметры listeners не входят в импорт исходящих подключений. Самостоятельный запуск этого слушателя не проверялся. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L81) |
| [config/inbound/listeners/http](https://wiki.metacubex.one/ru/config/inbound/listeners/http/) | Ограничение | Серверная сторона. Параметры listeners не входят в импорт исходящих подключений. Самостоятельный запуск этого слушателя не проверялся. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L81) |
| [config/inbound/listeners/hysteria2](https://wiki.metacubex.one/ru/config/inbound/listeners/hysteria2/) | Ограничение | Серверная сторона. Параметры listeners не входят в импорт исходящих подключений. Самостоятельный запуск этого слушателя не проверялся. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L81) |
| [config/inbound/listeners/hysteria2-realm](https://wiki.metacubex.one/ru/config/inbound/listeners/hysteria2-realm/) | Ограничение | Серверная сторона. Параметры listeners не входят в импорт исходящих подключений. Самостоятельный запуск этого слушателя не проверялся. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L81) |
| [config/inbound/listeners/mieru](https://wiki.metacubex.one/ru/config/inbound/listeners/mieru/) | Ограничение | Серверная сторона. Параметры listeners не входят в импорт исходящих подключений. Самостоятельный запуск этого слушателя не проверялся. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L81) |
| [config/inbound/listeners/mixed](https://wiki.metacubex.one/ru/config/inbound/listeners/mixed/) | Ограничение | Серверная сторона. Параметры listeners не входят в импорт исходящих подключений. Самостоятельный запуск этого слушателя не проверялся. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L81) |
| [config/inbound/listeners/naive](https://wiki.metacubex.one/ru/config/inbound/listeners/naive/) | Ограничение | Серверная сторона. Параметры listeners не входят в импорт исходящих подключений. Самостоятельный запуск этого слушателя не проверялся. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L81) |
| [config/inbound/listeners/redirect](https://wiki.metacubex.one/ru/config/inbound/listeners/redirect/) | Частично | Панель создаёт слушатель redir для TCP и проверяет конфликт порта. Ручной импорт слушателя исключён. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/tcp_ingress.rs) |
| [config/inbound/listeners/shadowquic](https://wiki.metacubex.one/ru/config/inbound/listeners/shadowquic/) | Ограничение | Серверная сторона. Параметры listeners не входят в импорт исходящих подключений. Самостоятельный запуск этого слушателя не проверялся. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L81) |
| [config/inbound/listeners/snell](https://wiki.metacubex.one/ru/config/inbound/listeners/snell/) | Ограничение | Серверная сторона. Параметры listeners не входят в импорт исходящих подключений. Самостоятельный запуск этого слушателя не проверялся. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L81) |
| [config/inbound/listeners/socks](https://wiki.metacubex.one/ru/config/inbound/listeners/socks/) | Частично | Внутренние SOCKS-слушатели обслуживают служебные операции и DNS клиентов. Конфигурация входящего SOCKS-сервера не импортируется. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/network/client_dns.rs) |
| [config/inbound/listeners/ss](https://wiki.metacubex.one/ru/config/inbound/listeners/ss/) | Ограничение | Серверная сторона. Параметры listeners не входят в импорт исходящих подключений. Самостоятельный запуск этого слушателя не проверялся. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L81) |
| [config/inbound/listeners/sudoku](https://wiki.metacubex.one/ru/config/inbound/listeners/sudoku/) | Ограничение | Серверная сторона. Параметры listeners не входят в импорт исходящих подключений. Самостоятельный запуск этого слушателя не проверялся. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L81) |
| [config/inbound/listeners/tproxy](https://wiki.metacubex.one/ru/config/inbound/listeners/tproxy/) | Ограничение | Серверная сторона. Параметры listeners не входят в импорт исходящих подключений. Самостоятельный запуск этого слушателя не проверялся. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L81) |
| [config/inbound/listeners/trojan](https://wiki.metacubex.one/ru/config/inbound/listeners/trojan/) | Ограничение | Серверная сторона. Параметры listeners не входят в импорт исходящих подключений. Самостоятельный запуск этого слушателя не проверялся. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L81) |
| [config/inbound/listeners/trusttunnel](https://wiki.metacubex.one/ru/config/inbound/listeners/trusttunnel/) | Ограничение | Серверная сторона. Параметры listeners не входят в импорт исходящих подключений. Самостоятельный запуск этого слушателя не проверялся. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L81) |
| [config/inbound/listeners/tuic-v4](https://wiki.metacubex.one/ru/config/inbound/listeners/tuic-v4/) | Ограничение | Серверная сторона. Параметры listeners не входят в импорт исходящих подключений. Самостоятельный запуск этого слушателя не проверялся. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L81) |
| [config/inbound/listeners/tuic-v5](https://wiki.metacubex.one/ru/config/inbound/listeners/tuic-v5/) | Ограничение | Серверная сторона. Параметры listeners не входят в импорт исходящих подключений. Самостоятельный запуск этого слушателя не проверялся. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L81) |
| [config/inbound/listeners/tun](https://wiki.metacubex.one/ru/config/inbound/listeners/tun/) | Ограничение | Используется управляемый корневой tun, произвольные слушатели tun через VPN-импорт не создаются. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/bootstrap.rs) |
| [config/inbound/listeners/tunnel](https://wiki.metacubex.one/ru/config/inbound/listeners/tunnel/) | Ограничение | Серверная сторона. Параметры listeners не входят в импорт исходящих подключений. Самостоятельный запуск этого слушателя не проверялся. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L81) |
| [config/inbound/listeners/vless](https://wiki.metacubex.one/ru/config/inbound/listeners/vless/) | Ограничение | Серверная сторона. Параметры listeners не входят в импорт исходящих подключений. Самостоятельный запуск этого слушателя не проверялся. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L81) |
| [config/inbound/listeners/vmess](https://wiki.metacubex.one/ru/config/inbound/listeners/vmess/) | Ограничение | Серверная сторона. Параметры listeners не входят в импорт исходящих подключений. Самостоятельный запуск этого слушателя не проверялся. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L81) |
| [config/inbound/port](https://wiki.metacubex.one/ru/config/inbound/port/) | Ограничение | Порты API, DNS и REDIRECT закреплены за процессами контейнера. Нет произвольного импорта портов из списка узлов. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/tcp_ingress.rs) |
| [config/inbound/tun](https://wiki.metacubex.one/ru/config/inbound/tun/) | Частично | В штатном шаблоне TUN включён, системный маршрут создаёт проект. Список настроек в документации шире. Не переносить auto-route без учёта RouterOS. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/bootstrap.rs) |
| [config/ntp](https://wiki.metacubex.one/ru/config/ntp/) | Ограничение | Редактор соединений не переносит настройки синхронизации времени. Раздел о работе с системными часами относится к ядру и окружению. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L1131) |
| [config/proxies](https://wiki.metacubex.one/ru/config/proxies/) | Частично | Импортирует список proxies и отдельные JSON-узлы. Пределы 200 записей и 2 МиБ. Ссылки на системные файлы и смена интерфейса запрещены. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L81) |
| [config/proxies/anytls](https://wiki.metacubex.one/ru/config/proxies/anytls/) | Проверить | Таймаут сессии заполняется через JSON. Обе стороны приняли reality-opts, хотя документация исключает эту комбинацию. Это не доказывает применение опции. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L303) |
| [config/proxies/built-in](https://wiki.metacubex.one/ru/config/proxies/built-in/) | Частично | В панели используются собственные назначения SELECTOR, TRANSIT и подмножество служебных действий. Семантика PASS зависит от редактора. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/network.rs) |
| [config/proxies/dialer-proxy](https://wiki.metacubex.one/ru/config/proxies/dialer-proxy/) | Ограничение | Запрещено передавать зависимости на произвольные узлы. Поддержка потребует контролируемого сопоставления ссылок. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L81) |
| [config/proxies/direct](https://wiki.metacubex.one/ru/config/proxies/direct/) | Ограничение | Служебное направление. Импорт как отдельного VPN-сервера отклонён. Не является обычным удалённым узлом. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L226) |
| [config/proxies/dns](https://wiki.metacubex.one/ru/config/proxies/dns/) | Ограничение | Служебное направление. Импорт как отдельного VPN-сервера отклонён. Не является обычным удалённым узлом. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L226) |
| [config/proxies/easytier](https://wiki.metacubex.one/ru/config/proxies/easytier/) | Ограничение | Разрешён клиентский режим с адресами пиров. Выходной узел и пользовательские слушатели ограничены. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L174) |
| [config/proxies/http](https://wiki.metacubex.one/ru/config/proxies/http/) | Проверить | У ядра поле sni. Форма и конвертер URI используют servername. В форме также есть udp и alpn, для которых в HttpOption нет прямых полей. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L472) |
| [config/proxies/hysteria](https://wiki.metacubex.one/ru/config/proxies/hysteria/) | Ошибка | JSON с protocol=udp попадает в разбор Xray. YAML того же подключения проходит. Импорт только с ports также отклонён. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L1015) |
| [config/proxies/hysteria2](https://wiki.metacubex.one/ru/config/proxies/hysteria2/) | Ошибка | Нет рабочего варианта только с ports. Валидатор и список obfs ограничены Salamander. Gecko принимает ядро. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L295) |
| [config/proxies/masque](https://wiki.metacubex.one/ru/config/proxies/masque/) | Частично | Форма покрывает основные поля. Панель проверяет форму DER и специальный режим h3-l4proxy. Настройки стека и алгоритма перегрузки требуют отдельной проверки. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L110) |
| [config/proxies/mieru](https://wiki.metacubex.one/ru/config/proxies/mieru/) | Ошибка | В ядре требуется либо port, либо port-range. Проверка и форма требуют port безусловно. Также не хватает ранней проверки username и transport. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L226) |
| [config/proxies/naive](https://wiki.metacubex.one/ru/config/proxies/naive/) | Ограничение | Naive исключён из исследованной сборки ядра флагом no_naive. Исправление одной формы недостаточно. [Код](https://github.com/MetaCubeX/mihomo/blob/d3dadabf36a8bc9b957f3b023e2b41d47cc17cd0/adapter/outbound/naive_stub.go) |
| [config/proxies/openvpn](https://wiki.metacubex.one/ru/config/proxies/openvpn/) | Частично | Поддержаны встроенные блоки и один remote. Ссылки на файлы, команды и ряд директив отклоняются. Есть отдельный белый список полей. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/openvpn.rs) |
| [config/proxies/rematch](https://wiki.metacubex.one/ru/config/proxies/rematch/) | Ограничение | Служебное направление. Импорт как отдельного VPN-сервера отклонён. Не является обычным удалённым узлом. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L226) |
| [config/proxies/shadowquic](https://wiki.metacubex.one/ru/config/proxies/shadowquic/) | Проверить | Документация требует username. Синтетическая запись с одним password также принята. Подключение без логина не подтверждено. [Код](https://github.com/MetaCubeX/mihomo/blob/d3dadabf36a8bc9b957f3b023e2b41d47cc17cd0/adapter/outbound/shadowquic.go) |
| [config/proxies/snell](https://wiki.metacubex.one/ru/config/proxies/snell/) | Частично | Snell v6 с корректной длиной PSK принят. Короткий PSK отклоняет уже ядро. В форме отсутствуют mode, reuse и userkey. [Код](https://github.com/MetaCubeX/mihomo/blob/d3dadabf36a8bc9b957f3b023e2b41d47cc17cd0/adapter/outbound/snell.go) |
| [config/proxies/socks](https://wiki.metacubex.one/ru/config/proxies/socks/) | Проверить | Базовая запись работает. Для TLS ядро берёт имя из Server. Форма предлагает servername и alpn. Нужен тест рукопожатия. [Код](https://github.com/MetaCubeX/mihomo/blob/d3dadabf36a8bc9b957f3b023e2b41d47cc17cd0/adapter/outbound/socks5.go#L173) |
| [config/proxies/ss](https://wiki.metacubex.one/ru/config/proxies/ss/) | Частично | Шифр aes-128-ctr принимается через JSON, хотя его нет в готовом списке. Неизвестный метод доходит до проверки ядром. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn.js) |
| [config/proxies/ssh](https://wiki.metacubex.one/ru/config/proxies/ssh/) | Частично | Логин и пароль проходят. Принимается встроенный PEM. Импорт пути к закрытому ключу запрещён намеренно. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L110) |
| [config/proxies/ssr](https://wiki.metacubex.one/ru/config/proxies/ssr/) | Ошибка | YAML с protocol=origin проходит. В JSON этот ключ ошибочно выбирает обработчик Xray. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L1015) |
| [config/proxies/sudoku](https://wiki.metacubex.one/ru/config/proxies/sudoku/) | Проверить | Форма показывает padding-min/max, а в структуре текущего ядра найден padding-rate. Вложенный httpmask принят в JSON. Для v2 нет отдельного server-key в форме. [Код](https://github.com/MetaCubeX/mihomo/blob/d3dadabf36a8bc9b957f3b023e2b41d47cc17cd0/adapter/outbound/sudoku.go#L50) |
| [config/proxies/tailscale](https://wiki.metacubex.one/ru/config/proxies/tailscale/) | Ограничение | Валидатор требует auth-key. Каталог состояния задаётся самой панелью. Работа с внешним контроллером не проверялась. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/sidecar.rs) |
| [config/proxies/tls](https://wiki.metacubex.one/ru/config/proxies/tls/) | Частично | Для VMess и VLESS используется servername, у Trojan и HTTP — sni. Сертификаты из произвольных файлов исключены импортёром. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L472) |
| [config/proxies/transport](https://wiki.metacubex.one/ru/config/proxies/transport/) | Ошибка | Варианты network разделены между проверкой JSON, разбором URI и формой. Проверены gRPC, XHTTP, mKCP и Mekya. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L329) |
| [config/proxies/trojan](https://wiki.metacubex.one/ru/config/proxies/trojan/) | Ошибка | Для REALITY панель требует tls=true, хотя у Trojan TLS встроен. Сравнение trreality, trreal2 и trrealyaml. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L247) |
| [config/proxies/trusttunnel](https://wiki.metacubex.one/ru/config/proxies/trusttunnel/) | Проверить | Обе проверки пропускают совместное указание max-connections и max-streams. Следует пояснить приоритет и проверить соединение. [Код](https://github.com/MetaCubeX/mihomo/blob/d3dadabf36a8bc9b957f3b023e2b41d47cc17cd0/adapter/outbound/trusttunnel.go) |
| [config/proxies/tuic](https://wiki.metacubex.one/ru/config/proxies/tuic/) | Проверить | V4 и V5 по отдельности проходят. Смешанные учётные поля тоже принимаются, хотя документация разделяет режимы. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L294) |
| [config/proxies/vless](https://wiki.metacubex.one/ru/config/proxies/vless/) | Частично | UUID и XHTTP auto прошли. Текстовый ID отвергается строже ядра. Не все параметры XHTTP и TLS имеют поля в форме. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L247) |
| [config/proxies/vmess](https://wiki.metacubex.one/ru/config/proxies/vmess/) | Ошибка | Форма предлагает mKCP и Mekya. При импорте и сохранении общий валидатор не допускает эти режимы. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L247) |
| [config/proxies/wg](https://wiki.metacubex.one/ru/config/proxies/wg/) | Исправлено | Одна и несколько записей peers проходят в рабочей ветке. Общий интервал keepalive. Проверены импорт, перезапуск, повторное сохранение и защита ключей. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L226) |
| [config/proxies/zerotier](https://wiki.metacubex.one/ru/config/proxies/zerotier/) | Ограничение | Проверяется идентификатор сети. Произвольные planet и state-dir не принимаются. Проверка сети не проводилась. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L165) |
| [config/proxy-groups](https://wiki.metacubex.one/ru/config/proxy-groups/) | Частично | Панель строит группы и проверяет зависимости. Поля include-all, override и фильтры файла не переносятся массово через импорт подключений. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/automation/groups.rs) |
| [config/proxy-groups/built-in](https://wiki.metacubex.one/ru/config/proxy-groups/built-in/) | Частично | GLOBAL — встроенная группа ядра. Основной маршрут панели управляет SELECTOR. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/native.rs) |
| [config/proxy-groups/fallback](https://wiki.metacubex.one/ru/config/proxy-groups/fallback/) | Частично | Стратегия fallback представлена. Переключение доступности живых серверов не измерялось. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/automation/strategy.rs) |
| [config/proxy-groups/load-balance](https://wiki.metacubex.one/ru/config/proxy-groups/load-balance/) | Частично | Есть round-robin, consistent-hashing и sticky-sessions. Для hash-key нет явного поля в редакторе стратегии. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/automation/strategy.rs) |
| [config/proxy-groups/relay](https://wiki.metacubex.one/ru/config/proxy-groups/relay/) | Ограничение | Устаревший вариант. Прямая подмена на dialer-proxy при импорте не поддерживается. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/native.rs) |
| [config/proxy-groups/select](https://wiki.metacubex.one/ru/config/proxy-groups/select/) | Частично | Панель сама создаёт группы выбора. Произвольные proxy-groups не загружаются из обычного YAML списка подключений. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/native.rs) |
| [config/proxy-groups/url-test](https://wiki.metacubex.one/ru/config/proxy-groups/url-test/) | Частично | Стратегия url-test представлена, параметры тестирования задаёт панель. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/automation/strategy.rs) |
| [config/proxy-providers](https://wiki.metacubex.one/ru/config/proxy-providers/) | Ограничение | Панель создаёт внутренний USER-MANAGED с inline payload. URL и правила стороннего поставщика из документа не выполняются. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn.rs) |
| [config/proxy-providers/content](https://wiki.metacubex.one/ru/config/proxy-providers/content/) | Частично | Обрабатываются YAML proxies, JSON, отдельные URI, Base64. Поле protocol в JSON может ошибочно переключить формат на Xray. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs#L978) |
| [config/rule-providers](https://wiki.metacubex.one/ru/config/rule-providers/) | Частично | Каталог оперирует проверенными источниками GeoDAT и локальными наборами. Произвольный раздел rule-providers не добавляется при импорте соединений. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/geo/catalog.rs) |
| [config/rule-providers/content](https://wiki.metacubex.one/ru/config/rule-providers/content/) | Частично | Есть обработка MRS domain и ipcidr, а также просмотр локальных форматов. Для inline classical проверяется ограниченный набор условий. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/geo.rs#L221) |
| [config/rules](https://wiki.metacubex.one/ru/config/rules/) | Пробел | Ручной редактор допускает базовые доменные и сетевые условия. В проверке отклонены DOMAIN-WILDCARD, IP-SUFFIX, DSCP, IN-*, правила процессов, обе сети /0 и выражение с запятой. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/network/policy.rs#L333) |
| [config/sniff](https://wiki.metacubex.one/ru/config/sniff/) | Частично | Во время полного перехвата панель настраивает HTTP, TLS и QUIC. Опции выводятся из маршрутов, общего редактора sniffer нет. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/scenario_capture.rs#L255) |
| [config/sub-rule](https://wiki.metacubex.one/ru/config/sub-rule/) | Частично | Ветви персональных сценариев формируются автоматически. Самостоятельная загрузка дерева sub-rules вместе с proxies не предусмотрена. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/personal.rs) |
| [config/tunnels](https://wiki.metacubex.one/ru/config/tunnels/) | Ограничение | Импорт соединения не создаёт пользовательские tunnels. Порты и системные слушатели назначаются контейнером. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/tcp_ingress.rs) |
| [example](https://wiki.metacubex.one/ru/example/) | Справка | Примеры полной конфигурации. Чужие listeners, DNS и правила не применяются при вставке обычного списка proxies. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs) |
| [example/conf](https://wiki.metacubex.one/ru/example/conf/) | Справка | Примеры полной конфигурации. Чужие listeners, DNS и правила не применяются при вставке обычного списка proxies. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs) |
| [groups](https://wiki.metacubex.one/ru/groups/) | Справка | Вводная или навигационная страница. Отдельный параметр в панели не требуется. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/BUILD-0.93b.md) |
| [handbook](https://wiki.metacubex.one/ru/handbook/) | Справка | Вводная или навигационная страница. Отдельный параметр в панели не требуется. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/BUILD-0.93b.md) |
| [handbook/dns](https://wiki.metacubex.one/ru/handbook/dns/) | Частично | Сопоставлено с перехватом LAN и обработкой доменных исключений на стороне UvpnC. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/scenario_capture.rs) |
| [handbook/out](https://wiki.metacubex.one/ru/handbook/out/) | Справка | Вводная или навигационная страница. Отдельный параметр в панели не требуется. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/BUILD-0.93b.md) |
| [handbook/route](https://wiki.metacubex.one/ru/handbook/route/) | Справка | Вводная или навигационная страница. Отдельный параметр в панели не требуется. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/BUILD-0.93b.md) |
| [handbook/syntax](https://wiki.metacubex.one/ru/handbook/syntax/) | Частично | Обычные YAML и JSON поддержаны. Внутри proxies запрещены произвольные якоря, ссылки и теги. Для шаблонов генератора WARP есть отдельный обработчик. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/warp_clash.rs) |
| [handbook/yq](https://wiki.metacubex.one/ru/handbook/yq/) | Справка | Инструмент обработки файлов вне панели. Импортёр UvpnC разбирает данные и не выполняет выражения yq. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs) |
| [handbook/yq/commands](https://wiki.metacubex.one/ru/handbook/yq/commands/) | Справка | Инструмент обработки файлов вне панели. Импортёр UvpnC разбирает данные и не выполняет выражения yq. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs) |
| [handbook/yq/formats](https://wiki.metacubex.one/ru/handbook/yq/formats/) | Справка | Инструмент обработки файлов вне панели. Импортёр UvpnC разбирает данные и не выполняет выражения yq. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs) |
| [handbook/yq/operator-index](https://wiki.metacubex.one/ru/handbook/yq/operator-index/) | Справка | Инструмент обработки файлов вне панели. Импортёр UvpnC разбирает данные и не выполняет выражения yq. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs) |
| [handbook/yq/operators-advanced](https://wiki.metacubex.one/ru/handbook/yq/operators-advanced/) | Справка | Инструмент обработки файлов вне панели. Импортёр UvpnC разбирает данные и не выполняет выражения yq. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs) |
| [handbook/yq/operators-aggregate](https://wiki.metacubex.one/ru/handbook/yq/operators-aggregate/) | Справка | Инструмент обработки файлов вне панели. Импортёр UvpnC разбирает данные и не выполняет выражения yq. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs) |
| [handbook/yq/operators-select](https://wiki.metacubex.one/ru/handbook/yq/operators-select/) | Справка | Инструмент обработки файлов вне панели. Импортёр UvpnC разбирает данные и не выполняет выражения yq. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs) |
| [handbook/yq/operators-string](https://wiki.metacubex.one/ru/handbook/yq/operators-string/) | Справка | Инструмент обработки файлов вне панели. Импортёр UvpnC разбирает данные и не выполняет выражения yq. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs) |
| [handbook/yq/operators-system](https://wiki.metacubex.one/ru/handbook/yq/operators-system/) | Справка | Инструмент обработки файлов вне панели. Импортёр UvpnC разбирает данные и не выполняет выражения yq. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs) |
| [handbook/yq/operators-traverse](https://wiki.metacubex.one/ru/handbook/yq/operators-traverse/) | Справка | Инструмент обработки файлов вне панели. Импортёр UvpnC разбирает данные и не выполняет выражения yq. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs) |
| [handbook/yq/operators-update](https://wiki.metacubex.one/ru/handbook/yq/operators-update/) | Справка | Инструмент обработки файлов вне панели. Импортёр UvpnC разбирает данные и не выполняет выражения yq. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs) |
| [handbook/yq/recipes](https://wiki.metacubex.one/ru/handbook/yq/recipes/) | Справка | Инструмент обработки файлов вне панели. Импортёр UvpnC разбирает данные и не выполняет выражения yq. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs) |
| [handbook/yq/tips](https://wiki.metacubex.one/ru/handbook/yq/tips/) | Справка | Инструмент обработки файлов вне панели. Импортёр UvpnC разбирает данные и не выполняет выражения yq. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/rust/src/vpn/parse.rs) |
| [startup](https://wiki.metacubex.one/ru/startup/) | Справка | Описание клиентских платформ или установки. Для контейнера UvpnC используется собственная сборка и управление в RouterOS. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/BUILD-0.93b.md) |
| [startup/client](https://wiki.metacubex.one/ru/startup/client/) | Справка | Описание клиентских платформ или установки. Для контейнера UvpnC используется собственная сборка и управление в RouterOS. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/BUILD-0.93b.md) |
| [startup/client/client](https://wiki.metacubex.one/ru/startup/client/client/) | Справка | Описание клиентских платформ или установки. Для контейнера UvpnC используется собственная сборка и управление в RouterOS. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/BUILD-0.93b.md) |
| [startup/faq](https://wiki.metacubex.one/ru/startup/faq/) | Справка | Описание клиентских платформ или установки. Для контейнера UvpnC используется собственная сборка и управление в RouterOS. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/BUILD-0.93b.md) |
| [startup/service](https://wiki.metacubex.one/ru/startup/service/) | Справка | Описание клиентских платформ или установки. Для контейнера UvpnC используется собственная сборка и управление в RouterOS. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/BUILD-0.93b.md) |
| [startup/web](https://wiki.metacubex.one/ru/startup/web/) | Справка | Описание клиентских платформ или установки. Для контейнера UvpnC используется собственная сборка и управление в RouterOS. [Код](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/60f8358d4970480336b4305032142d10e9fe6d4d/experiments/ax3-lab/BUILD-0.93b.md) |

## Проверенные файлы

- Панель Fix 1 — SHA-256 `d4829e7e5d39d0ab3cc3cb698fc4411e95a2db926028bef6ba4647f09af21883`
- Mihomo Fix 1 — SHA-256 `26ebcd39a937830788562e7925574f5fac6acf04c8a33b5c992c28f4147ca0ed`
- Панель с правкой WG — SHA-256 `89c453ff327b97361e0e34b4ae7fe5d54fd8e6e3bb80f4ef7e689fc79933490c`
