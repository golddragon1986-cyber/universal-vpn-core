<a name="english"></a>

# Universal VPN Core

**English** · [Русский](#русский)　 |　 **[Install on MikroTik ↓](#install)** · [Features](#features) · [Quick setup](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Quick-setup) · [User guide](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/English)

**UvpnC runs on your MikroTik router.** It uses Mihomo in a RouterOS container. Add a VPN subscription or server once, then use the local web panel to choose which devices and sites use it. No VPN app is needed on your phone, laptop or TV.

[![A MikroTik router sends laptop traffic to a VPN server in Helsinki and TV traffic directly to the ISP](docs/images/network-en.svg)](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Personal-scenarios)

**One network, two routes.** In this example the laptop uses the VPN for every site. The TV uses it only for sites on the block lists. [Set up this example →](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Personal-scenarios)

<a name="install"></a>

## Install UvpnC on MikroTik

**[Step-by-step installation →](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation)**　·　[Latest installer and files](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest)　·　[Update an existing installation](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Upgrade)

1. **Check the router.** Run the [WinBox check](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation#preflight) from your LAN. You need ARMv7 or ARM64, the RouterOS `container` package and permission to use `container` and `fetch`.
2. **Choose the image.** The standard build uses less RAM. UPX saves disk space. [Compare storage and RAM for your network](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation#choose).
3. **Back up RouterOS.** Keep a separate WinBox connection. The installer configures client routing and DNS. Run **one** fresh-install command from the [latest release](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest) or the section below.

<details>
<summary><strong>Fresh install commands for WinBox</strong> · Standard and UPX</summary>

For a new container only. If `172.31.41.0/24` is in use, [choose a different VETH subnet](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/VETH-network#install) first. In **WinBox → New Terminal**, run the command for your chosen build. The script detects the architecture.

**Standard image** · At least 256 MiB free disk space on ARMv7 or 320 MiB on ARM64. The installer prefers a suitable external ext4 drive.

```routeros
{ :global uvpn083Package "plain"; /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/v0.83b/scripts/install-latest.rsc" dst-path="uvpn-install-083.rsc" check-certificate=yes; /import file-name="uvpn-install-083.rsc" }
```

**UPX image** · At least 48 MiB free disk space and 96 MiB free RAM on ARMv7, or 81 MiB and 192 MiB on ARM64. [Check RAM for active devices](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation#ram-load) as well.

```routeros
{ :global uvpn083Package "upx"; /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/v0.83b/scripts/install-latest.rsc" dst-path="uvpn-install-083.rsc" check-certificate=yes; /import file-name="uvpn-install-083.rsc" }
```

</details>

**First connection.** Open the LAN address printed by the installer. In [Quick setup](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Quick-setup), import your subscription or server, test it and enable it. Select the server as the **Main route**, choose a **Scenario** and apply. With `DIRECT` selected, traffic still goes through your ISP.

<a name="features"></a>

## What you can do in the panel

The **main route** selects the VPN server or load balancer. The **scenario** decides which requests use it. Apply shared rules across the network and give individual devices or subnets their own routes and DNS settings.

| What you want to do | Where to start |
|---|---|
| Add your VPN | [Import a subscription, server link or file](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Subscriptions-and-connections). Supported profiles include WireGuard, AmneziaWG and OpenVPN. |
| Choose which sites use the VPN | [Pick a built-in scenario](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Built-in-scenarios) for all traffic, blocked sites, sites outside Russia or allow lists. |
| Make a site an exception | [Find the matching domain or IP rule](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Rules-and-logs#match), then [send the site through your ISP](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Rules-and-logs#example) in a copy of the scenario. |
| Set a policy for one device | [Find it by DHCP](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Clients-and-DNS#dhcp), assign a [personal scenario](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Personal-scenarios) and [check DNS](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Clients-and-DNS#dns). |
| See why a site used a particular server | [Trace a request](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Route-diagnostics#trace) without contacting the site, then [inspect a live connection](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Route-diagnostics#monitor) to see the matching rule and exit. |
| Monitor the router | Check traffic, connection counts and [peak RAM](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Core-status). Save a [backup](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Backup-and-restore) before changing network settings. |

<details>
<summary><strong>See the web panel</strong> · Live traffic, current route and router load</summary>

![UvpnC Overview with a Helsinki route, traffic charts and container memory](docs/images/panel-en.png)

Sample data. Use **EN** or **RU** in the top right to [change the panel language](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Change-language).

</details>

<details>
<summary><strong>Manual installation, checksums and source code</strong></summary>

[Manual installation](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Manual-installation) · [Router checklist](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Prepare-MikroTik) · [External storage](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation#storage)

| Architecture | Standard image | UPX image |
|---|---|---|
| ARMv7 (`arm`) | [ARMv7 TAR](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-armv7.tar) | [ARMv7 UPX TAR](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-armv7-upx.tar) |
| ARM64 (`arm64`) | [ARM64 TAR](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-arm64.tar) | [ARM64 UPX TAR](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-arm64-upx.tar) |

Check [compatibility and installation instructions](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/README.md) before importing. The ARM64 build targets 4 KiB kernel pages.

[SHA-256](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/SHA256SUMS) · [Build info](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/BUILD-INFO.json) · [Patched Mihomo source](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.83b/mihomo-v1.19.35-uvpnc-source.tar.gz) · [Build instructions](experiments/ax3-lab/BUILD-0.83b.md)

[Changes in 0.83b and upgrade instructions](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.83b)

</details>

**[Open the wiki](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/English)** · [Troubleshooting](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Troubleshooting) · [Restore direct access](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Recovery-and-removal#disable) · [Release notes](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest)

---

## Русский

[English](#english) · **Русский**　 |　 **[Установка на MikroTik ↓](#установка)** · [Возможности](#возможности) · [Быстрая настройка](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Быстрая-настройка) · [Руководство](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Русский)

**UvpnC запускает ядро Mihomo на роутере MikroTik** в контейнере RouterOS. Добавьте подписку или сервер в локальной веб-панели и выберите, каким устройствам и сайтам нужен VPN. Устанавливать приложение на каждый телефон, ноутбук и телевизор не нужно.

[![MikroTik направляет трафик ноутбука через VPN-сервер в Хельсинки, а телевизора — через провайдера](docs/images/network-ru.svg)](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Персональные-сценарии)

**Одна сеть, два маршрута.** В этом примере ноутбук открывает все внешние сайты через Хельсинки. Телевизор использует VPN только для сайтов из списков блокировок. [Настроить по примеру →](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Персональные-сценарии)

<a name="установка"></a>

## Установка UvpnC на MikroTik

**[Пошаговая установка →](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Установка)**　·　[Установщик и файлы](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest)　·　[Обновление работающей системы](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Обновление)

1. **Проверьте роутер.** Из локальной сети выполните [короткую проверку в WinBox](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Установка#preflight). Нужны ARMv7 или ARM64, пакет `container` и разрешения `container` и `fetch` в RouterOS.
2. **Выберите образ.** Обычная сборка экономит ОЗУ, а UPX занимает меньше места на диске. [Сравните требования для своей сети](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Установка#choose).
3. **Сохраните резервную копию RouterOS.** Оставьте отдельный доступ через WinBox. Установщик настраивает маршруты и DNS клиентов. Выполните **одну** команду чистой установки из [последнего релиза](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest) или из блока ниже.

<details>
<summary><strong>Команды чистой установки в WinBox</strong> · Обычный образ и UPX</summary>

Только для новой установки. Если подсеть `172.31.41.0/24` занята, сначала [смените подсеть VETH](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Сеть-VETH#install). В **WinBox → New Terminal** выполните команду для выбранной сборки. Скрипт сам определит архитектуру.

**Обычный образ** · Для установки нужны 256 МиБ свободного места на ARMv7 или 320 МиБ на ARM64. В первую очередь установщик ищет подходящий внешний диск ext4.

```routeros
{ :global uvpn083Package "plain"; /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/v0.83b/scripts/install-latest.rsc" dst-path="uvpn-install-083.rsc" check-certificate=yes; /import file-name="uvpn-install-083.rsc" }
```

**Образ UPX** · На ARMv7 нужны 48 МиБ свободного места и 96 МиБ свободной ОЗУ, на ARM64 — 81 МиБ и 192 МиБ соответственно. Отдельно [оцените ОЗУ под нагрузкой](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Установка#ram-load).

```routeros
{ :global uvpn083Package "upx"; /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/v0.83b/scripts/install-latest.rsc" dst-path="uvpn-install-083.rsc" check-certificate=yes; /import file-name="uvpn-install-083.rsc" }
```

</details>

**Первое подключение.** Откройте адрес панели из отчёта установщика. В [быстрой настройке](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Быстрая-настройка) добавьте подписку или сервер, проверьте соединение и включите его. Выберите сервер в поле **Основной маршрут**, задайте **Сценарий** и примените изменения. Если оставить `DIRECT`, трафик пойдёт через провайдера.

<a name="возможности"></a>

## Что можно настроить в панели

В поле **Основной маршрут** выберите сервер или балансировщик. **Сценарий** определяет, какие запросы пойдут по этому маршруту. Для отдельных устройств и подсетей можно задать свои маршруты и DNS, сохранив общие правила для остальной сети.

| Задача | С чего начать |
|---|---|
| Подключить свой VPN | [Добавьте подписку, ссылку на сервер или файл](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Подписки-и-соединения). Поддерживаются в том числе профили WireGuard, AmneziaWG и OpenVPN. |
| Выбрать сайты для VPN | [Сравните четыре сценария](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Сценарии) для всего трафика, заблокированных ресурсов, сайтов за пределами России и белых списков. |
| Открывать один сайт через провайдера | [Найдите правило по домену или IP](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Проверка-маршрута#match) и [добавьте исключение](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Проверка-маршрута#example) в копию сценария. |
| Задать правила для устройства | [Найдите его в DHCP](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Клиенты-и-DNS#dhcp), назначьте [персональный сценарий](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Персональные-сценарии) и [проверьте DNS](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Клиенты-и-DNS#dns). |
| Узнать, почему сайт открылся через конкретный сервер | [Рассчитайте путь запроса](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Диагностика-маршрутов#trace) без обращения к сайту. В [активном соединении](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Диагностика-маршрутов#monitor) посмотрите, какое правило сработало и куда ушёл трафик. |
| Следить за нагрузкой | Проверьте трафик, число соединений и [пиковый расход ОЗУ](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Состояние-ядра). Перед изменениями сети сохраните [резервную копию](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Резервная-копия). |

<details>
<summary><strong>Посмотреть веб-панель</strong> · Трафик, текущий маршрут и нагрузка на роутер</summary>

![Главная UvpnC с маршрутом через Хельсинки, графиками трафика и расходом ОЗУ](docs/images/panel-ru.png)

На снимке показаны учебные данные. Для [смены языка панели](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Смена-языка) нажмите **EN** или **RU** в правом верхнем углу.

</details>

<details>
<summary><strong>Установка вручную, контрольные суммы и исходники</strong></summary>

[Установка из файлов](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Ручная-установка) · [Проверка роутера](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Подготовка-MikroTik) · [Внешний накопитель](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Установка#storage)

| Архитектура | Обычный образ | Образ UPX |
|---|---|---|
| ARMv7 (`arm`) | [ARMv7 TAR](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-armv7.tar) | [ARMv7 UPX TAR](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-armv7-upx.tar) |
| ARM64 (`arm64`) | [ARM64 TAR](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-arm64.tar) | [ARM64 UPX TAR](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-arm64-upx.tar) |

Перед импортом проверьте [совместимость и порядок установки](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/README.md). Сборка ARM64 рассчитана на страницы памяти ядра 4 КиБ.

[SHA-256](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/SHA256SUMS) · [Сведения о сборке](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/BUILD-INFO.json) · [Исходники Mihomo с патчами](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.83b/mihomo-v1.19.35-uvpnc-source.tar.gz) · [Сборка из исходников](experiments/ax3-lab/BUILD-0.83b.md)

[Изменения и обновление до 0.83b](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.83b) · [Импорт WARP](experiments/ax3-lab/WARP-IMPORT.md)

</details>

**[Открыть вики](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Русский)** · [Решение проблем](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Диагностика) · [Вернуть прямой доступ](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Отключение-и-удаление#disable) · [Что нового](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest)
