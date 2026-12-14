# Установка и удаление Universal VPN Core 0.75b

> [!CAUTION]
> **С более ранних версий обновиться до 0.75b нельзя. Нужна чистая установка.**
>
> Сохраните на компьютере резервные копии RouterOS и панели, адреса подписок и свои правила. Удалите прежнюю установку скриптом **её версии**. При установке 0.75b используйте новый пустой каталог данных. Не подключайте к нему старый том `/etc/mihomo`.

Прежняя панель обновлялась архивом Python `panel.tar.gz`. В 0.75b панель и служба запуска собраны на Rust и входят в образ. Изменились запуск Mihomo, формат рабочего состояния и управление маршрутами RouterOS. Старый обновлятор не заменяет эти части контейнера. Перенос старого каталога целиком может привести к расхождению настроек панели и правил на роутере.

**Что можно перенести.** После чистой установки в разделе «Резервная копия» можно импортировать из копии Python-панели 0.7.3 формата 2 новые HTTPS-подписки и обычные соединения Mihomo. Соединения останутся выключенными, автоматизация подписок не запустится. Профили, сценарии, правила, DNS, задачи и скрипты настройте заново.

Если на роутере уже есть Universal VPN Core, сохраните отдельно настройки клиентов, маршруты и DNS. Для удаления старого выпуска откройте инструкцию именно его версии, например [0.72b](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.72b/version/0.72b/universal-vpn/README.md). Для возврата к прежней версии понадобятся её образ и копия данных. Сохраните их вне роутера.

## Перед установкой

Работайте из доверенной локальной сети. При переключении DNS и маршрутов может пропасть удалённый доступ. Скрипты рассчитаны на RouterOS 7.25.x с пакетом `container`. Проверьте конфигурацию в терминале MikroTik.

```routeros
/system/resource/print
/system/package/print where name=container
/system/device-mode/print
/interface/list/member/print
/ip/dns/print
/ip/service/print where name=www-ssl
```

- Архитектура должна быть `arm` (ARMv7) или `arm64`. Пакет [Container](https://manual.mikrotik.com/docs/containers/) должен быть установлен и включён.
- В [device mode](https://manual.mikrotik.com/docs/system-information-and-utilities/device-mode/) нужны `container=yes` и `fetch=yes`. Если необходимо, выполните `/system/device-mode/update container=yes fetch=yes` и подтвердите изменение физически по указаниям RouterOS.
- Проверьте правильность времени, доступ к GitHub по HTTPS и наличие работающего внешнего IPv4 DNS на роутере. Укажите клиентские интерфейсы в списке `LAN`, интернет-интерфейс в `WAN`. Сети `172.31.41.0/24` и `198.18.0.0/16`, порты TCP 19091 и 8443 должны быть свободны.
- Скрипт создаёт служебную сеть, сертификаты и пользователя RouterOS для панели. Ему нужна отключённая служба `www-ssl` с исходными настройками. Если вы уже используете её для управления, установщик прервёт работу. Не отключайте имеющийся доступ ради установки. REST для контейнера ограничивается адресом `172.31.41.2/32`.
- Проверьте состав `LAN`. Панель открывается по HTTP в этой сети. Не включайте в неё гостевые или недоверенные интерфейсы и не публикуйте порт 19091 в интернете.

## Как выбрать образ

| RouterOS | Без сжатия | Сжатие UPX |
|---|---|---|
| `arm` · ARM32, ARMv7 | [armv7.tar](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.75b/universal-vpn-core-armv7.tar) · 30,77 МиБ | [armv7-upx.tar](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.75b/universal-vpn-core-armv7-upx.tar) · 26,15 МиБ |
| `arm64` · ARM64 | [arm64.tar](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.75b/universal-vpn-core-arm64.tar) · 31,84 МиБ | [arm64-upx.tar](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.75b/universal-vpn-core-arm64-upx.tar) · 28,03 МиБ |

Указан размер TAR для скачивания. При достаточном месте выбирайте обычный образ. UPX уменьшает размер установленных файлов панели и Mihomo, но при запуске им может потребоваться больше ОЗУ.

Во всех вариантах один Mihomo v1.19.35, панель Rust, пустой список подписок и начальный маршрут DIRECT. Лимит памяти контейнера скрипт не устанавливает.

## Автоматическая установка из GitHub

Загрузчик выбирает единственный подходящий диск ext4 с правом записи. Если такого диска нет, он проверяет внутреннее хранилище. До загрузки необходимо 256 МиБ для ARMv7 или 320 МиБ для ARM64. При нескольких подходящих дисках используйте ручную установку. Каталог `universal-vpn` на выбранном диске должен быть свободен.

Выполните **одну** из команд в терминале MikroTik. Загрузчик сам определит архитектуру.

**Обычный образ**

```routeros
{ :global uvpn075Package "plain"; /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/v0.75b/scripts/install-latest.rsc" dst-path="uvpn-install-075.rsc" check-certificate=yes; /import file-name="uvpn-install-075.rsc" }
```

**Сжатый образ UPX**

```routeros
{ :global uvpn075Package "upx"; /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/v0.75b/scripts/install-latest.rsc" dst-path="uvpn-install-075.rsc" check-certificate=yes; /import file-name="uvpn-install-075.rsc" }
```

Команда загружает с GitHub четыре скрипта и один образ из выпуска `v0.75b`, сверяет размеры файлов, устанавливает контейнер и ждёт распаковки. После сверки идентификатора образа скрипт включает автозапуск. Перед включением клиентских маршрутов он проверяет панель, число процессов Mihomo и DNS.

## Ручная установка

1. Скачайте из [релиза](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.75b) **один** TAR своей архитектуры, [01-install.rsc](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.75b/01-install.rsc), [02-enable-routing.rsc](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.75b/02-enable-routing.rsc), [03-disable-routing.rsc](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.75b/03-disable-routing.rsc) и [04-uninstall.rsc](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.75b/04-uninstall.rsc). Сверьте SHA-256 с [SHA256SUMS](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.75b/SHA256SUMS). Например, в PowerShell в каталоге загрузки выполните `Get-FileHash -Algorithm SHA256 -Path *.tar,*.rsc`.
2. В WinBox → Files создайте пустой каталог `universal-vpn` в корне выбранного диска ext4. Для внутренней памяти используйте `flash/universal-vpn`, если есть каталог `flash`, иначе `universal-vpn`. Загрузите в него четыре скрипта и TAR без переименования и распаковки. Сразу после загрузки на диске должно оставаться 160 МиБ для ARMv7 или 192 МиБ для ARM64.
3. Подставьте **свой путь** вместо `usb1-part1/universal-vpn` во всех примерах ниже. Выполните первую команду и дождитесь сообщения `Image verified`.

```routeros
/import file-name="usb1-part1/universal-vpn/01-install.rsc"
```

4. Только после успешной проверки запустите контейнер и включите маршрутизацию.

```routeros
/container start [find where name="universal-vpn-core" and interface="uvpn-main-veth"]
/import file-name="usb1-part1/universal-vpn/02-enable-routing.rsc"
```

## Проверка и первый запуск

```routeros
/container/print proplist=name,arch,interface,start-on-boot,memory-current
/ip/route/print where dst-address="198.18.0.0/16"
/ip/firewall/nat/print where comment="uvpn-main: routing"
```

Ожидаются флаг `R`, включённый автозапуск, активный маршрут FakeIP через `172.31.41.2` и правила для TCP и UDP 53. При ошибке проверки готовности сначала проверьте журнал контейнера, DNS и доступность диска. После устранения причины повторите шаг 4 для уже установленного контейнера, пропустив команду запуска, если он работает.

Откройте показанный в терминале адрес панели с устройства в LAN. Например, если адрес роутера `192.168.88.1`, откройте `http://192.168.88.1:19091/`. В «Быстрой настройке» добавьте подписку или соединение, выберите основной маршрут, сценарий, DNS и клиентов. Проверьте результат с клиентского устройства.

Для сценариев с RealIP панель при необходимости создаёт отдельную таблицу `uvpn-rc-…` с маршрутом `0.0.0.0/0` через контейнер. Основной маршрут в `main` сохраняется. В режиме выборочного FakeIP общий перехват LAN может быть выключен. Для обхода контейнера и экспорта сетей при нескольких WAN проверьте шлюз таблицы `uvpn-main-direct` и настройте его вручную, если установщик не смог однозначно определить выход.

## Временно отключить перенаправление

В панели выберите DIRECT, снимите индивидуальные политики и отключите экспорт сетей в RouterOS. Затем выполните команду ниже. Она оставляет контейнер и данные на месте.

```routeros
/import file-name="usb1-part1/universal-vpn/03-disable-routing.rsc"
```

Для возврата перенаправления на работающем контейнере выполните `02-enable-routing.rsc`. Обновите DNS-кеш и соединения клиентов.

## Полное удаление 0.75b

> [!WARNING]
> **Скрипт удалит контейнер и данные в его каталогах `rootfs` и `data`, включая подписки и настройки.** Сохраните копии на компьютер до выполнения команды. Скрипт предназначен только для установки 0.75b, созданной этим комплектом.

Используйте фактический путь из отчёта установщика. Подтверждение действует один раз. После ввода команды дополнительного запроса не будет.

```routeros
{ :global uvpnRemove075 "DELETE-0.75b"; /import file-name="usb1-part1/universal-vpn/04-uninstall.rsc" }
```

Скрипт проверит маркер и владельца ресурсов, остановит контейнер, удалит его правила, выделенные служебные объекты и рабочие данные. Файлы выпуска и сам каталог `universal-vpn` останутся. Для повторной установки с GitHub проверьте содержимое и освободите этот путь. Пакет Container, device mode и собственные настройки администратора скрипт не сбрасывает.
