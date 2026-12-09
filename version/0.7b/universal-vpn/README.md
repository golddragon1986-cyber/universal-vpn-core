# Установка Universal VPN Core · ARMv7 и ARM64 · 0.7b

Образы поставляются с панелью 0.7.1 и патченым Mihomo 1.19.34. При первом запуске открывается мастер быстрой настройки с исходным маршрутом DIRECT. Добавьте VPN-подключения, подписки и балансировщики через панель.

Комплект подходит для внутреннего хранилища и внешнего диска. Установщик читает `architecture-name` и выбирает `universal-vpn-core-armv7.tar` для `arm` или `universal-vpn-core-arm64.tar` для `arm64`. Скопируйте четыре скрипта и образ для своего роутера в папку `universal-vpn`. Оба образа можно держать в одной папке. Если установщик обнаружит прежнюю установку, сохраните настройки панели перед полным удалением по разделу 5. Полное удаление стирает данные контейнера.

## Что изменилось в 0.7b

- Подписки Happ и Mihomo YAML. Профиль Happ с несколькими выходами представлен одним подключением с собственным пулом в Mihomo. Правила, DNS и источники GeoDAT доступны в редакторе сценария профиля.
- При смене основного маршрута профиль подписки подставляет связанный сценарий. Сценарий можно заменить вручную. Мастер показывает DNS-группы черновика и измеряет скорость выбранного маршрута. При остановке замера сохраняются завершённые проходы.
- Именованное автопереключение хранит основной и резервный сценарии отдельными копиями. Одна задача планировщика переводит на резерв и возвращает основной канал и сценарий. Для подписок доступны отдельные шаблоны проверки срока и остатка трафика в МиБ и изменения состояния.
- DNS-группы поддерживают зоны, выбор маршрута и FakeIP. Для источников GeoDAT можно задавать зеркала, в правилах доступны протоколы и порты. Панель показывает маршруты внутри контейнера отдельно от записей RouterOS.

## Возможности конфигурации

- Основной маршрут, сценарии, правила, DNS, ручные IP-маршруты и настройки клиентов сохраняются в черновик. Для включения изменений нажмите «Применить конфигурацию».
- DNS-группы задают порядок обращения к серверам, последовательный или параллельный режим, зоны и маршрут. NXDOMAIN завершает запрос.
- Для DNS и правил можно выбрать «Основной маршрут». Такие записи следуют его переключению. Явно заданный маршрут сохраняется.
- На вкладке GeoDAT можно загрузить файлы `.dat` и `.mrs` или добавить ссылки на источники. Образы содержат ссылки на встроенные источники. Файлы загружаются при подготовке сценария или вручную.

## 1. Подготовка

Сохраните резервную копию RouterOS. Выполните в терминале MikroTik:

> ```routeros
> /system resource print
> /system package print
> /system device-mode print
> /file print where name="flash"
> /disk print
> /interface list member print
> ```

Если пакет `container` отсутствует, скачайте пакет для установленной версии RouterOS и архитектуры, указанной в `architecture-name` (`arm` или `arm64`). Загрузите NPK в корень списка **WinBox → Files** и перезагрузите роутер. [Загрузки MikroTik](https://mikrotik.com/download).

Если в Device Mode указано `container: no`, выполните в терминале MikroTik и подтвердите изменение по подсказке роутера:

> ```routeros
> /system device-mode update container=yes
> ```

Скопируйте папку `universal-vpn` в корень внешнего диска ext4 или во внутреннее хранилище. На роутере должна быть одна копия каждого установочного скрипта. Для внутренней памяти используйте каталог `flash`, если он есть в WinBox → Files. Иначе используйте корень Files. [Документация MikroTik по хранилищу](https://manual.mikrotik.com/docs/system-information-and-utilities/files/#storage-details).

Установщик задаёт мягкий порог памяти контейнера **160 МиБ** и жёсткий лимит **200 МиБ**. Требуется версия RouterOS с поддержкой параметра `memory-max`.

После копирования архива для `rootfs` и `data` требуется **200 МиБ** свободного места на ARMv7 и **256 МиБ** на ARM64. При нехватке внутренней памяти установщик ищет один подходящий внешний диск ext4. Архив и скрипты остаются в исходной папке. Если архив скопирован на внешний диск, этот диск должен быть доступен для записи и иметь требуемый запас места. Установщик остановится при нехватке места, нескольких подходящих дисках для автоматического переноса или нескольких копиях образа.

Автоматический установщик из GitHub проверяет свободное место перед загрузкой образа. Минимум составляет **256 МиБ** на ARMv7 и **320 МиБ** на ARM64.

Установщик настраивает HTTPS REST на порту 8443 для панели и ограничивает доступ адресом контейнера. Для установки служба www-ssl должна быть отключена и иметь штатные настройки порта, сертификата и доступных адресов. Маршруты из правил появятся после включения маршрутизации скриптом 02-enable-routing.rsc и синхронизации панели.

Установщик определяет клиентские сети по IPv4-адресам интерфейсов из списка `LAN`. Если список доверенных интерфейсов называется иначе, задайте одинаковое значение `lan` в обоих скриптах. Список `WAN` должен включать выходы в интернет. Подсети `172.31.41.0/24` и `198.18.0.0/16` должны быть свободны.

## 2. Установка

Проверьте скрипт в терминале MikroTik:

> ```routeros
> {
>     :local scriptName "01-install.rsc"
>     :local scriptPath ("universal-vpn/" . $scriptName)
>     :if ([:len [/file find where name="flash"]] > 0) do={ :set scriptPath ("flash/" . $scriptPath) }
>     :local hits [:len [/file find where name=$scriptPath]]
>     :foreach disk in=[/disk find where mount-filesystem=yes] do={
>         :local mount [/disk get $disk mount-point]
>         :if ([:len $mount] > 0 && $mount != "flash") do={
>             :local candidate ($mount . "/universal-vpn/" . $scriptName)
>             :if ([:len [/file find where name=$candidate]] = 1) do={ :set scriptPath $candidate; :set hits ($hits + 1) }
>         }
>     }
>     :if ($hits != 1) do={ :error "Expected exactly one copy of the script in universal-vpn" }
>     /import file-name=$scriptPath verbose=yes dry-run
> }
> ```

Если проверка прошла без ошибок, выполните:

> ```routeros
> {
>     :local scriptName "01-install.rsc"
>     :local scriptPath ("universal-vpn/" . $scriptName)
>     :if ([:len [/file find where name="flash"]] > 0) do={ :set scriptPath ("flash/" . $scriptPath) }
>     :local hits [:len [/file find where name=$scriptPath]]
>     :foreach disk in=[/disk find where mount-filesystem=yes] do={
>         :local mount [/disk get $disk mount-point]
>         :if ([:len $mount] > 0 && $mount != "flash") do={
>             :local candidate ($mount . "/universal-vpn/" . $scriptName)
>             :if ([:len [/file find where name=$candidate]] = 1) do={ :set scriptPath $candidate; :set hits ($hits + 1) }
>         }
>     }
>     :if ($hits != 1) do={ :error "Expected exactly one copy of the script in universal-vpn" }
>     /import file-name=$scriptPath
> }
> /container print detail where name="universal-vpn-core"
> ```

Установщик ждёт окончания распаковки и сообщает об успехе, когда контейнер переходит в `S` (остановлен). Если за 15 минут контейнер не перешёл в `S`, проверьте его статус и журнал контейнера. После успешного завершения запустите контейнер:

> ```routeros
> /container start [find where name="universal-vpn-core" and interface="uvpn-main-veth"]
> /log print follow where topics~"container"
> ```

Дождитесь `STARTUP READY`, нажмите Ctrl+C и откройте панель с ПК из локальной сети по адресу роутера на порту `19091` (например, `http://192.168.88.1:19091/`). Установщик выводит адрес панели для вашего роутера. Проверьте DNS на клиентском ПК:

> ```powershell
> nslookup example.com 172.31.41.2
> ```

После чистой установки основной маршрут — DIRECT. Домены вне списков маршрутизации должны получать реальный адрес вне `198.18.0.0/16`.

## 3. Подключение клиентов

Когда контейнер запущен и DNS отвечает, проверьте скрипт в терминале MikroTik:

> ```routeros
> {
>     :local scriptName "02-enable-routing.rsc"
>     :local scriptPath ("universal-vpn/" . $scriptName)
>     :if ([:len [/file find where name="flash"]] > 0) do={ :set scriptPath ("flash/" . $scriptPath) }
>     :local hits [:len [/file find where name=$scriptPath]]
>     :foreach disk in=[/disk find where mount-filesystem=yes] do={
>         :local mount [/disk get $disk mount-point]
>         :if ([:len $mount] > 0 && $mount != "flash") do={
>             :local candidate ($mount . "/universal-vpn/" . $scriptName)
>             :if ([:len [/file find where name=$candidate]] = 1) do={ :set scriptPath $candidate; :set hits ($hits + 1) }
>         }
>     }
>     :if ($hits != 1) do={ :error "Expected exactly one copy of the script in universal-vpn" }
>     /import file-name=$scriptPath verbose=yes dry-run
> }
> ```

После успешной проверки выполните:

> ```routeros
> {
>     :local scriptName "02-enable-routing.rsc"
>     :local scriptPath ("universal-vpn/" . $scriptName)
>     :if ([:len [/file find where name="flash"]] > 0) do={ :set scriptPath ("flash/" . $scriptPath) }
>     :local hits [:len [/file find where name=$scriptPath]]
>     :foreach disk in=[/disk find where mount-filesystem=yes] do={
>         :local mount [/disk get $disk mount-point]
>         :if ([:len $mount] > 0 && $mount != "flash") do={
>             :local candidate ($mount . "/universal-vpn/" . $scriptName)
>             :if ([:len [/file find where name=$candidate]] = 1) do={ :set scriptPath $candidate; :set hits ($hits + 1) }
>         }
>     }
>     :if ($hits != 1) do={ :error "Expected exactly one copy of the script in universal-vpn" }
>     /import file-name=$scriptPath
> }
> /ip route print detail where comment="uvpn-main: routing"
> /ip firewall nat print stats where comment="uvpn-main: routing"
> ```

Ожидается маршрут `198.18.0.0/16` через `172.31.41.2`. Обычные IPv4 DNS-запросы клиентов по TCP/UDP 53 перенаправляются в контейнер. Настройки DHCP и DNS самого роутера сохраняются. Скрипт также включает автозапуск контейнера.

## 4. Откат маршрутизации

Выполните в терминале MikroTik:

> ```routeros
> {
>     :local scriptName "03-disable-routing.rsc"
>     :local scriptPath ("universal-vpn/" . $scriptName)
>     :if ([:len [/file find where name="flash"]] > 0) do={ :set scriptPath ("flash/" . $scriptPath) }
>     :local hits [:len [/file find where name=$scriptPath]]
>     :foreach disk in=[/disk find where mount-filesystem=yes] do={
>         :local mount [/disk get $disk mount-point]
>         :if ([:len $mount] > 0 && $mount != "flash") do={
>             :local candidate ($mount . "/universal-vpn/" . $scriptName)
>             :if ([:len [/file find where name=$candidate]] = 1) do={ :set scriptPath $candidate; :set hits ($hits + 1) }
>         }
>     }
>     :if ($hits != 1) do={ :error "Expected exactly one copy of the script in universal-vpn" }
>     /import file-name=$scriptPath
> }
> ```

Контейнер и его данные сохраняются. Удаляются маршрут Fake-IP и правила перенаправления DNS.

## 5. Полное удаление

Скрипт удаляет контейнер, его настройки и каталоги `rootfs` и `data`, включая профили. Архив и установочные скрипты остаются на исходном носителе.

Проверьте скрипт в терминале MikroTik:

> ```routeros
> {
>     :local scriptName "04-uninstall.rsc"
>     :local scriptPath ("universal-vpn/" . $scriptName)
>     :if ([:len [/file find where name="flash"]] > 0) do={ :set scriptPath ("flash/" . $scriptPath) }
>     :local hits [:len [/file find where name=$scriptPath]]
>     :foreach disk in=[/disk find where mount-filesystem=yes] do={
>         :local mount [/disk get $disk mount-point]
>         :if ([:len $mount] > 0 && $mount != "flash") do={
>             :local candidate ($mount . "/universal-vpn/" . $scriptName)
>             :if ([:len [/file find where name=$candidate]] = 1) do={ :set scriptPath $candidate; :set hits ($hits + 1) }
>         }
>     }
>     :if ($hits != 1) do={ :error "Expected exactly one copy of the script in universal-vpn" }
>     /import file-name=$scriptPath verbose=yes dry-run
> }
> ```

После успешной проверки выполните:

> ```routeros
> {
>     :local scriptName "04-uninstall.rsc"
>     :local scriptPath ("universal-vpn/" . $scriptName)
>     :if ([:len [/file find where name="flash"]] > 0) do={ :set scriptPath ("flash/" . $scriptPath) }
>     :local hits [:len [/file find where name=$scriptPath]]
>     :foreach disk in=[/disk find where mount-filesystem=yes] do={
>         :local mount [/disk get $disk mount-point]
>         :if ([:len $mount] > 0 && $mount != "flash") do={
>             :local candidate ($mount . "/universal-vpn/" . $scriptName)
>             :if ([:len [/file find where name=$candidate]] = 1) do={ :set scriptPath $candidate; :set hits ($hits + 1) }
>         }
>     }
>     :if ($hits != 1) do={ :error "Expected exactly one copy of the script in universal-vpn" }
>     /import file-name=$scriptPath
> }
> ```

После сообщения об успешном удалении проверьте состояние:

> ```routeros
> /container print where interface="uvpn-main-veth"
> /interface print where name~"^uvpn-main-"
> /ip address print where comment="uvpn-main: base"
> /ip route print where comment="uvpn-main: routing"
> /ip firewall nat print where comment~"^uvpn-main:"
> /ip firewall filter print where comment~"^uvpn-main:"
> /container mounts print where list="uvpn-main"
> /container envs print where list="uvpn-main"
> /ip firewall address-list print where list="uvpn-main-lan"
> /file print where name~"universal-vpn.install-marker"
> ```

Списки должны быть пустыми или содержать только заголовки. На носителе, указанном установщиком в строке Storage, проверьте, что каталоги `rootfs` и `data` исчезли. На клиентском ПК проверьте обычный DNS:

> ```powershell
> nslookup example.com
> ```

Архив `SEED-STATE.tgz` содержит ссылки на источники GeoDAT, пустой список правил и метаданные версии панели.
