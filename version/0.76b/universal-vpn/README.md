# Установка и удаление Universal VPN Core 0.76b

> [!CAUTION]
> **Только чистая установка. Обновление поверх предыдущих версий, включая 0.75b, не поддерживается.**
>
> Сохраните на компьютере резервные копии RouterOS и панели, адреса подписок, сценарии и правила. Для удаления используйте скрипт установленной версии. Подготовьте пустой каталог. Старый том `/etc/mihomo` подключать к новой установке нельзя.

В 0.76b изменились базовая система Alpine, исполняемые файлы и комплект установочных скриптов. Обновление панели или отдельного компонента не заменяет весь образ. Скрипты сверяют идентификатор образа и метку своей версии, чтобы защитить существующую установку. Для 0.75b сохранена [отдельная инструкция](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.76b/version/0.75b/universal-vpn/README.md).

**Что можно перенести.** После чистой установки в разделе «Резервная копия» можно импортировать из копии Python-панели 0.7.3 формата 2 новые HTTPS-подписки и обычные соединения Mihomo. Соединения останутся выключенными, автоматизация подписок не запустится. Профили, сценарии, правила, DNS, задачи и скрипты настройте заново.

Для отката сохраните прежний TAR и копию данных вне устройства. Отдельно запишите настройки клиентов, маршрутов и DNS.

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

## Выбор образа

| Архитектура RouterOS | Обычный TAR | TAR с UPX |
|---|---|---|
| `arm` · ARM32, ARMv7 | [armv7.tar](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.76b/universal-vpn-core-armv7.tar) · 27,88 МиБ | [armv7-upx.tar](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.76b/universal-vpn-core-armv7-upx.tar) · 19,23 МиБ |
| `arm64` · ARM64 | [arm64.tar](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.76b/universal-vpn-core-arm64.tar) · 28,54 МиБ | [arm64-upx.tar](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.76b/universal-vpn-core-arm64-upx.tar) · 20,73 МиБ |

Указан объём загрузки. Установщику требуется дополнительное место для распаковки.

**Оба образа ARM64 рассчитаны на ядро со страницами 4 КиБ.** Для устройств со страницами 16 или 64 КиБ эти сборки не подходят. Если места хватает, выбирайте обычный образ. UPX экономит место на накопителе и требует больше оперативной памяти при работе.

## Автоматическая установка из GitHub

Если подходят несколько внешних дисков и требуется выбрать один из них, используйте ручную установку. Каталог `universal-vpn` на целевом диске должен отсутствовать. При установке UPX проверьте, что в других каталогах `universal-vpn` нет прежнего `01-install.rsc`, образов и рабочих данных. Загрузчик оставляет существующие файлы на месте.

Выполните **одну** команду в терминале MikroTik. Архитектуру загрузчик определит сам.

**Обычный образ.** Приоритет у внешнего диска ext4. Перед загрузкой нужно 256 МиБ свободного места для ARM32 или 320 МиБ для ARM64.

```routeros
{ :global uvpn076Package "plain"; /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/8f15b6204bf3fbabe8b7d1b86135691f79d34ab1/scripts/install-latest.rsc" dst-path="uvpn-install-076.rsc" check-certificate=yes; /import file-name="uvpn-install-076.rsc" }
```

**UPX.** Приоритет у внутреннего накопителя. Перед загрузкой нужно 192 МиБ свободной ОЗУ и 65 МиБ на диске для ARM32 или 81 МиБ для ARM64. Временный диск `uvpn076ram` создаётся автоматически.

```routeros
{ :global uvpn076Package "upx"; /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/8f15b6204bf3fbabe8b7d1b86135691f79d34ab1/scripts/install-latest.rsc" dst-path="uvpn-install-076.rsc" check-certificate=yes; /import file-name="uvpn-install-076.rsc" }
```

Загрузчик сверяет размеры файлов с метаданными выпуска. После проверки идентификатора образа скрипт включает автозапуск. До подключения клиентских маршрутов он проверяет панель, число процессов Mihomo и DNS.

Дождитесь сообщения об успешной установке. Откройте показанный в терминале адрес панели с устройства в LAN, например `http://192.168.88.1:19091/`. В «Быстрой настройке» добавьте подписку или соединение, выберите основной маршрут, сценарий, DNS и клиентов.

## Ручная установка

Скачайте из [выпуска 0.76b](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.76b) один подходящий TAR и четыре скрипта `01-install.rsc`, `02-enable-routing.rsc`, `03-disable-routing.rsc`, `04-uninstall.rsc`. Сверьте файлы с [SHA256SUMS](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.76b/SHA256SUMS). В PowerShell используйте `Get-FileHash -Algorithm SHA256 -Path *.tar,*.rsc`.

**1. Подготовьте постоянный каталог.** В WinBox → Files создайте пустой `universal-vpn` в корне выбранного ext4. Для внутренней памяти используйте `flash/universal-vpn`, если есть каталог `flash`, иначе `universal-vpn`. Положите сюда скрипты 02–04.

**2. Выберите вариант.**

- **Обычный.** Добавьте в тот же каталог `01-install.rsc` из Assets и обычный TAR без переименования и распаковки. После копирования на диске должно оставаться 160 МиБ для ARM32 или 192 МиБ для ARM64.
- **UPX.** Добавьте в постоянный каталог `01-install.rsc` из того же выпуска. В этом каталоге должны быть только скрипты. После копирования оставьте минимум 64 МиБ для ARM32 или 80 МиБ для ARM64. Проверьте отсутствие других каталогов с `universal-vpn/01-install.rsc`. Создайте отдельный временный диск для TAR следующей командой.

```routeros
/disk add type=tmpfs slot=uvpn076ram tmpfs-max-size=48M smb-sharing=no media-sharing=no
```

Дождитесь появления диска `uvpn076ram` в Files и загрузите туда только `universal-vpn-core-armv7-upx.tar` или `universal-vpn-core-arm64-upx.tar` без переименования. После загрузки должно оставаться не менее 128 МиБ свободного ОЗУ. При перезагрузке файлы на [tmpfs](https://manual.mikrotik.com/docs/hardware/disks/) исчезают. Если такой диск уже существует, сначала выясните, кому он принадлежит.

**3. Запустите установку.** Подставьте **свой путь** вместо `usb1-part1/universal-vpn` во всех примерах ниже. Выполните первую команду и дождитесь сообщения `Image verified`.

```routeros
/import file-name="usb1-part1/universal-vpn/01-install.rsc"
```

**4. Для ручной установки UPX** после сообщения `Image verified` удалите только созданный на шаге 2 диск с архивом. Если извлечение ещё идёт или на диске есть другие данные, оставьте его на месте. При автоматической установке загрузчик делает это сам.

```routeros
/disk remove [find where slot="uvpn076ram" and type="tmpfs" and mount-point="uvpn076ram"]
```

**5. Только после успешной проверки** запустите контейнер и включите маршрутизацию.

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

Ожидаются флаг `R`, включённый автозапуск, активный маршрут FakeIP через `172.31.41.2` и правила для TCP и UDP 53. При ошибке проверки готовности сначала проверьте журнал контейнера, DNS и доступность диска. После устранения причины повторите шаг 5 для уже установленного контейнера, пропустив команду запуска, если он работает.

Откройте показанный в терминале адрес панели с устройства в LAN. Например, если адрес роутера `192.168.88.1`, откройте `http://192.168.88.1:19091/`. В «Быстрой настройке» добавьте подписку или соединение, выберите основной маршрут, сценарий, DNS и клиентов. Проверьте результат с клиентского устройства.

Для сценариев с RealIP панель при необходимости создаёт отдельную таблицу `uvpn-rc-…` с маршрутом `0.0.0.0/0` через контейнер. Основной маршрут в `main` сохраняется. В режиме выборочного FakeIP общий перехват LAN может быть выключен. Для обхода контейнера и экспорта сетей при нескольких WAN проверьте шлюз таблицы `uvpn-main-direct` и настройте его вручную, если установщик не смог однозначно определить выход.

## Временно отключить перенаправление

В панели выберите DIRECT, снимите индивидуальные политики и отключите экспорт сетей в RouterOS. Затем выполните команду ниже. Она оставляет контейнер и данные на месте.

```routeros
/import file-name="usb1-part1/universal-vpn/03-disable-routing.rsc"
```

Для возврата перенаправления на работающем контейнере выполните `02-enable-routing.rsc`. Обновите DNS-кеш и соединения клиентов.

## Полное удаление 0.76b

> [!WARNING]
> **Скрипт удалит контейнер и данные в его каталогах `rootfs` и `data`, включая подписки и настройки.** Сохраните копии на компьютер до выполнения команды. Скрипт предназначен только для установки 0.76b, созданной этим комплектом.

Используйте фактический путь из отчёта установщика. Подтверждение действует один раз. После ввода команды дополнительного запроса не будет.

```routeros
{ :global uvpnRemove076 "DELETE-0.76b"; /import file-name="usb1-part1/universal-vpn/04-uninstall.rsc" }
```

Скрипт проверит маркер и владельца ресурсов, остановит контейнер, удалит его правила, выделенные служебные объекты и рабочие данные. Файлы выпуска и сам каталог `universal-vpn` останутся. Для повторной установки с GitHub проверьте содержимое и освободите этот путь. Пакет Container, device mode и собственные настройки администратора скрипт не сбрасывает.

[Установка и удаление](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.76b/version/0.76b/universal-vpn/README.md) · [Контрольные суммы](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.76b/SHA256SUMS) · [Сведения о сборках](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.76b/BUILD-INFO.json) · [Исходники Mihomo](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.76b/mihomo-v1.19.35-uvpnc-source.tar.gz) · [Сборка из исходников](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.76b/experiments/ax3-lab/BUILD-0.76b.md)
