<a name="english"></a>

# Universal VPN Core

**English** · [Русский](#русский)　 |　 **[Install on MikroTik ↓](#install)** · [Features](#features) · [Quick setup](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Quick-setup) · [User guide](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/English)

**UvpnC runs on your MikroTik router.** It uses Mihomo in a RouterOS container. Add a VPN subscription or server once, then use the local web panel to choose which devices and sites use it. No VPN app is needed on your phone, laptop or TV.

[![A MikroTik router sends laptop traffic to a VPN server in Helsinki and TV traffic directly to the ISP](docs/images/network-en.svg)](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Personal-scenarios)

**One network, two routes.** In this example the laptop uses the VPN for every site. The TV uses it only for sites on the block lists. [Set up this example →](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Personal-scenarios)

<a name="install"></a>

## Install on MikroTik

**[Fresh installation →](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation)**　·　[Latest installer and files](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest)　·　[Update an existing router](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Upgrade)

**Already running UvpnC?** Check **Overview → System → Image**. Moving from stock 0.83b to 0.9b requires a [RouterOS image migration](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Image-migration) to install the TCP REDIRECT libraries. Keep the existing container and data in place.

1. Back up RouterOS. Keep an independent WinBox connection from your LAN. [Check the router](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation#preflight), install the `container` package and enable `container` and `fetch` in device mode.
2. [Check the network and HTTPS service](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Prepare-MikroTik#access). If `172.31.41.0/24` overlaps your network, [choose a VETH subnet](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/VETH-network#install) first. Setup changes client routing and DNS.
3. Choose an image using the **free** space and RAM before download. Full uses less RAM. UPX uses less disk space. [Estimate RAM for your clients](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation#ram-chart).

| RouterOS | Full · disk / RAM | UPX · disk / RAM |
|---|---:|---:|
| ARMv7 (`arm`) | 100 / 48 MiB | 50 / 100 MiB |
| ARM64 (`arm64`) | 100 / 60 MiB | 50 / 120 MiB |

**New installation only.** Check that `uvpn-menu-09.rsc` is unused in **Files**. Paste this line into **WinBox → New Terminal**.

```routeros
{ /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/v0.9b/scripts/install-latest.rsc" dst-path="uvpn-menu-09.rsc" check-certificate=yes; /import file-name="uvpn-menu-09.rsc" }
```

At **Image** and **Disk number**, press `Enter` for the first eligible choice, enter another number or use `0` to cancel. Check the drive name before confirming. The installer stores one TAR in RAM and removes it after verification. Wait for `Panel from LAN`.

**First connection.** Open the printed LAN address. In [Quick setup](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Quick-setup), import a subscription or server, test it and enable it. Select the server as the **Main route**, choose a **Scenario** and apply. If the route is `DIRECT`, traffic continues through your ISP.

<a name="features"></a>

## How UvpnC handles a request

RouterOS sends selected clients and destinations over VETH. Inside the container, **REDIRECT handles new IPv4 TCP connections** except DNS and service addresses. **UDP uses TUN with GSO.** Mihomo applies the client policy and scenario. The main route can be a VPN server or a [load balancer](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Load-balancing). [Follow the traffic path →](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Traffic-flow)

| Goal | Use the panel |
|---|---|
| Connect a provider | [Import a subscription, URI or file](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Subscriptions-and-connections). Supported profiles include WireGuard, AmneziaWG and OpenVPN. [WARP exports](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/WARP-import) create inactive scenarios for review. |
| Select sites | [Choose a built-in scenario](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Built-in-scenarios), [search MetaCubeX](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/GeoDAT) or [exclude one domain](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Rules-and-logs#example). |
| Set a policy per device | [Find the client by DHCP](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Clients-and-DNS#dhcp), assign a [personal scenario](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Personal-scenarios) and [check DNS](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Clients-and-DNS#dns). |
| Compare servers | [Test one channel or all enabled channels](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Channel-speed). Check the estimated traffic before starting. |
| Diagnose a route | [Trace a request](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Route-diagnostics#trace) without contacting the site, then [inspect a live connection](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Route-diagnostics#monitor) to see the actual rule and exit. |
| Plan resources | [Check peak RAM](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Core-status), [estimate disk space for Xray and sing-box](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation#extra-clients) and [back up the panel](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Backup-and-restore). |

<details>
<summary><strong>See the web panel</strong> · Traffic, main route and router load</summary>

![UvpnC Overview with sample traffic and a selective scenario](docs/images/panel-en.png)

Use **EN** or **RU** in the top right to [change the panel language](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Change-language).

</details>

<details>
<summary><strong>Manual installation, checksums and source</strong></summary>

[Install from files](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Manual-installation) · [External storage](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation#storage) · [Release instructions](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/README.md)

| Architecture | Full | UPX |
|---|---|---|
| ARMv7 | [armv7.tar](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-armv7.tar) | [armv7-upx.tar](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-armv7-upx.tar) |
| ARM64 | [arm64.tar](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-arm64.tar) | [arm64-upx.tar](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-arm64-upx.tar) |

Use one release for the TAR, scripts and checksums. ARM64 images target 4 KiB kernel pages. The ARMv7 tools archive is a build input. Do not upload it as a container.

[SHA-256](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/SHA256SUMS) · [Build info](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/BUILD-INFO.json) · [Mihomo source](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.9b/mihomo-v1.19.35-uvpnc-source.tar.gz) · [Traffic accounting patch](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.9b/mihomo-meter-groups.patch) · [Build](experiments/ax3-lab/BUILD-0.9b.md) · [Validation](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/VALIDATION.md)

</details>

**[Open the wiki](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/English)** · [Troubleshooting](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Troubleshooting) · [Migration recovery](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Image-migration#recovery) · [Latest release](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest)

---

## Русский

[English](#english) · **Русский**　 |　 **[Установка на MikroTik ↓](#установка)** · [Возможности](#возможности) · [Быстрая настройка](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Быстрая-настройка) · [Руководство](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Русский)

**UvpnC запускает ядро Mihomo на роутере MikroTik** в контейнере RouterOS. Добавьте подписку или сервер в локальной веб-панели и выберите, каким устройствам и сайтам нужен VPN. Устанавливать приложение на каждый телефон, ноутбук и телевизор не нужно.

[![MikroTik направляет трафик ноутбука через VPN-сервер в Хельсинки, а телевизора — через провайдера](docs/images/network-ru.svg)](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Персональные-сценарии)

**Одна сеть, два маршрута.** В этом примере ноутбук открывает все внешние сайты через Хельсинки. Телевизор использует VPN только для сайтов из списков блокировок. [Настроить по примеру →](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Персональные-сценарии)

<a name="установка"></a>

## Установка на MikroTik

**[Чистая установка →](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Установка)**　·　[Установщик и файлы](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest)　·　[Обновление работающей системы](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Обновление)

**Если UvpnC уже работает**, проверьте **Главная → Система → Образ**. Для перехода со штатной 0.83b на 0.9b нужен [перенос образа через RouterOS](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Перенос-образа). Обновление одной панели не установит библиотеки TCP REDIRECT. Оставьте контейнер и его данные на месте.

1. Сохраните резервную копию RouterOS и отдельный доступ через WinBox из LAN. [Проверьте роутер](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Установка#preflight), установите пакет `container` и разрешите `container` и `fetch` в режиме устройства.
2. [Проверьте сеть и службу HTTPS](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Подготовка-MikroTik#access). Если подсеть `172.31.41.0/24` занята, сначала [выберите подсеть VETH](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Сеть-VETH#install). Установка меняет маршрутизацию и DNS клиентов.
3. Сверьте **свободное** место и ОЗУ до загрузки. Full экономит оперативную память, UPX занимает меньше места на диске. [Оцените ОЗУ по числу клиентов](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Установка#ram-chart).

| RouterOS | Full · диск / ОЗУ | UPX · диск / ОЗУ |
|---|---:|---:|
| ARMv7 (`arm`) | 100 / 48 МиБ | 50 / 100 МиБ |
| ARM64 (`arm64`) | 100 / 60 МиБ | 50 / 120 МиБ |

**Только для новой установки.** Убедитесь, что имя `uvpn-menu-09.rsc` свободно в **Files**. Вставьте строку в **WinBox → New Terminal**.

```routeros
{ /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/v0.9b/scripts/install-latest.rsc" dst-path="uvpn-menu-09.rsc" check-certificate=yes; /import file-name="uvpn-menu-09.rsc" }
```

В меню **Image** и **Disk number** клавиша `Enter` выбирает первый подходящий вариант. Для другого варианта введите его номер, для отмены — `0`. Сверьте имя диска. Установщик загрузит один TAR в ОЗУ и удалит его после проверки. Дождитесь сообщения `Panel from LAN`.

**Первое подключение.** Откройте адрес из отчёта. В [быстрой настройке](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Быстрая-настройка) добавьте подписку или сервер, проверьте его и включите. Выберите сервер в поле **Основной маршрут**, задайте **Сценарий** и примените изменения. При `DIRECT` трафик продолжит идти через провайдера.

<a name="возможности"></a>

## Как UvpnC обрабатывает запрос

RouterOS передаёт выбранный трафик по VETH. В контейнере **REDIRECT обрабатывает новые TCP-соединения IPv4**, кроме DNS и служебных адресов. **UDP проходит через TUN с GSO.** Mihomo учитывает политику клиента и сценарий. Основным маршрутом может быть сервер или [балансировщик](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Балансировка). [Проследить путь трафика →](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Как-идёт-трафик)

| Задача | Что открыть в панели |
|---|---|
| Подключить свой VPN | [Добавьте подписку, ссылку или файл](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Подписки-и-соединения). Поддерживаются профили WireGuard, AmneziaWG и OpenVPN. При [импорте WARP](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Импорт-WARP) создаётся отдельный неактивный сценарий. |
| Выбрать сайты | [Сравните встроенные сценарии](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Сценарии), [найдите категорию MetaCubeX](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Наборы-GeoDAT) или [добавьте исключение для домена](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Проверка-маршрута#example). |
| Настроить одно устройство | [Найдите клиента в DHCP](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Клиенты-и-DNS#dhcp), назначьте [персональный сценарий](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Персональные-сценарии) и [проверьте DNS](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Клиенты-и-DNS#dns). |
| Сравнить серверы | [Измерьте скорость одного канала или всех включённых каналов](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Скорость-каналов). Перед запуском оцените расход трафика. |
| Проверить маршрут | [Рассчитайте путь запроса](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Диагностика-маршрутов#trace) без обращения к сайту. В [активном соединении](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Диагностика-маршрутов#monitor) посмотрите правило и фактический выход. |
| Оценить ресурсы | Проверьте [пиковый расход ОЗУ](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Состояние-ядра), [место для Xray и sing-box](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Установка#extra-clients) и [сохраните копию настроек](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Резервная-копия). |

<details>
<summary><strong>Посмотреть панель</strong> · Трафик, маршрут и нагрузка на роутер</summary>

![Главная UvpnC с учебными данными и выборочным сценарием](docs/images/panel-ru.png)

Для [смены языка панели](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Смена-языка) нажмите **EN** или **RU** в правом верхнем углу.

</details>

<details>
<summary><strong>Ручная установка, контрольные суммы и исходники</strong></summary>

[Установка из файлов](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Ручная-установка) · [Внешний накопитель](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Установка#storage) · [Инструкция выпуска](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/README.md)

| Архитектура | Full | UPX |
|---|---|---|
| ARMv7 | [armv7.tar](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-armv7.tar) | [armv7-upx.tar](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-armv7-upx.tar) |
| ARM64 | [arm64.tar](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-arm64.tar) | [arm64-upx.tar](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-arm64-upx.tar) |

Берите TAR, скрипты и контрольные суммы из одного выпуска. Образы ARM64 рассчитаны на страницы ядра 4 КиБ. Архив утилит ARMv7 нужен для сборки. Не загружайте его вместо контейнера.

[SHA-256](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/SHA256SUMS) · [Сведения о сборке](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/BUILD-INFO.json) · [Исходники Mihomo](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.9b/mihomo-v1.19.35-uvpnc-source.tar.gz) · [Патч учёта трафика](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.9b/mihomo-meter-groups.patch) · [Сборка](experiments/ax3-lab/BUILD-0.9b.md) · [Проверки](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/VALIDATION.md)

</details>

**[Открыть вики](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Русский)** · [Диагностика](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Диагностика) · [Восстановление при переносе](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Перенос-образа#recovery) · [Последний релиз](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest)
