<a name="english"></a>

# Universal VPN Core

**English** · [Русский](#русский)　 |　 **[Install on MikroTik ↓](#install)** · [Features](#features) · [Quick setup](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Quick-setup) · [User guide](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/English)

**UvpnC runs on your MikroTik router.** It uses Mihomo in a RouterOS container. Add a VPN subscription or server once, then use the local web panel to choose which devices and sites use it. No VPN app is needed on your phone, laptop or TV.

[![A MikroTik router sends laptop traffic to a VPN server in Helsinki and TV traffic directly to the ISP](docs/images/network-en.svg)](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Personal-scenarios)

**One network, two routes.** In this example the laptop uses the VPN for every site. The TV uses it only for sites on the block lists. [Set up this example →](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Personal-scenarios)

<a name="install"></a>

## Install UvpnC on MikroTik

**[Step-by-step installation →](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation)**　·　[Installer and files](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.9b)　·　[Update an existing installation](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.9b/version/0.9b/universal-vpn/README.md)

1. **Check the router.** Run the [WinBox check](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation#preflight) from your LAN. You need ARMv7 or ARM64, the RouterOS `container` package and permission to use `container` and `fetch`.
2. **Choose the image.** The standard build uses less RAM. UPX saves disk space. [Compare storage and RAM for your network](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation#choose).
3. **Back up RouterOS.** Keep a separate WinBox connection. Installation changes client routing and DNS.

### Fresh install of 0.9b with image and drive selection

**Already running stock 0.83b?** Keep the container and its data. Use the [RouterOS upgrade with automatic rollback](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.9b/version/0.9b/universal-vpn/README.md). For a new installation, check free disk space and RAM.

| Architecture | Image | Free disk | Free RAM | Measured RAM peak on 0.81b |
|---|---|---:|---:|---:|
| ARMv7 | Full | **100 MiB** | **48 MiB** | 38.7 MiB |
| ARMv7 | UPX | **50 MiB** | **100 MiB** | 81.8 MiB |
| ARM64 | Full | **100 MiB** | **60 MiB** | 48.9 MiB |
| ARM64 | UPX | **50 MiB** | **120 MiB** | 97.1 MiB |

The minimum free RAM **before download** is the measured peak plus 20%, rounded up to the next multiple of 4 MiB. Calculations use unrounded measurements. The 0.81b tests staged Full on disk and UPX in RAM. The peak for Full may differ with RAM staging. The disk budget includes 15 MiB for subscription data and logs. [Measurements and estimates for your network](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation#ram).

Keep `www-ssl` disabled on port 443 with certificate `none`. An existing `available-from` list is supported. Setup saves the list and restricts HTTPS REST on port 8443 to the container IP. Use the installed copy of `04-uninstall.rsc` to restore the original list when removing UvpnC.

Check that `uvpn-menu-09.rsc` is unused in **Files**. Paste the entire line into **WinBox → New Terminal**. The [installer](https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/v0.9b/scripts/install-latest.rsc) detects the architecture.

```routeros
{ /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/v0.9b/scripts/install-latest.rsc" dst-path="uvpn-menu-09.rsc" check-certificate=yes; /import file-name="uvpn-menu-09.rsc" }
```

At **Image**, press **Enter** to select the first image that fits. The default is `1` (Full) if enough RAM and storage are available, or `2` (UPX) if only UPX fits. At **Disk number**, press **Enter** for the first eligible drive. `Internal` comes first when it fits, followed by writable ext4 drives such as `usb1-part1`. Enter a different number to override the default. **Enter `0` to cancel.**

The installer downloads only the selected TAR to the temporary `uvpn09ram` RAM disk. After extraction and image verification the installer removes that disk and the archive. The container, settings and scripts remain on the selected drive. If the service subnet is in use, [choose a different VETH subnet](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/VETH-network#install). Wait for `Panel from LAN`.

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

[Manual installation](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.9b/version/0.9b/universal-vpn/README.md) · [Router checklist](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Prepare-MikroTik) · [External storage](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation#storage)

| Architecture | Standard image | UPX image |
|---|---|---|
| ARMv7 (`arm`) | [ARMv7 TAR](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.9b/universal-vpn-core-armv7.tar) | [ARMv7 UPX TAR](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.9b/universal-vpn-core-armv7-upx.tar) |
| ARM64 (`arm64`) | [ARM64 TAR](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.9b/universal-vpn-core-arm64.tar) | [ARM64 UPX TAR](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.9b/universal-vpn-core-arm64-upx.tar) |

Follow [the RAM disk installation guide](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.9b/version/0.9b/universal-vpn/README.md) before importing. The ARM64 build targets 4 KiB kernel pages.

[SHA-256](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.9b/SHA256SUMS) · [Build info](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.9b/BUILD-INFO.json) · [Patched Mihomo source](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.9b/mihomo-v1.19.35-uvpnc-source.tar.gz) · [ARM64 meter2](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.9b/mihomo-meter-groups.patch) · [Build instructions](experiments/ax3-lab/BUILD-0.9b.md)

[Changes in 0.9b and upgrade instructions](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.9b)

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

**[Пошаговая установка →](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Установка)**　·　[Установщик и файлы](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.9b)　·　[Обновление работающей системы](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.9b/version/0.9b/universal-vpn/README.md)

1. **Проверьте роутер.** Из локальной сети выполните [короткую проверку в WinBox](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Установка#preflight). Нужны ARMv7 или ARM64, пакет `container` и разрешения `container` и `fetch` в RouterOS.
2. **Выберите образ.** Обычная сборка экономит ОЗУ, а UPX занимает меньше места на диске. [Сравните требования для своей сети](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Установка#choose).
3. **Сохраните резервную копию RouterOS.** Оставьте отдельный доступ через WinBox. При установке изменятся маршруты и DNS клиентов.

### Чистая установка 0.9b с выбором образа и диска

**Уже установлена штатная 0.83b?** Сохраните контейнер и его данные. Используйте [обновление через RouterOS с автоматическим откатом](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.9b/version/0.9b/universal-vpn/README.md). Для новой установки проверьте свободное место и ОЗУ.

| Архитектура | Образ | Свободно на диске | Свободно ОЗУ | Пик ОЗУ в замере 0.81b |
|---|---|---:|---:|---:|
| ARMv7 | Полный | **100 МиБ** | **48 МиБ** | 38,7 МиБ |
| ARMv7 | UPX | **50 МиБ** | **100 МиБ** | 81,8 МиБ |
| ARM64 | Полный | **100 МиБ** | **60 МиБ** | 48,9 МиБ |
| ARM64 | UPX | **50 МиБ** | **120 МиБ** | 97,1 МиБ |

Минимум свободной ОЗУ **до загрузки** равен измеренному пику с запасом 20%, округлённому вверх до ближайших 4 МиБ. Расчёт использует исходные замеры до округления. В тесте 0.81b полный TAR хранился на диске, а UPX — в ОЗУ. С новым RAM-диском фактический пик для полного образа может отличаться. В требования к диску уже входят 15 МиБ под подписки и журналы. [Замеры и расчёт для вашей сети](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Установка#ram).

Служба `www-ssl` должна быть выключена, порт — 443, сертификат — `none`. Список `available-from` можно оставить. Установщик сохранит его и разрешит HTTPS REST на порту 8443 только с IP контейнера. При удалении используйте сохранённый установщиком `04-uninstall.rsc`, чтобы вернуть исходный список.

Убедитесь, что имя `uvpn-menu-09.rsc` в **Files** свободно. Вставьте всю строку в **WinBox → New Terminal**. [Установщик](https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/v0.9b/scripts/install-latest.rsc) сам определит архитектуру.

```routeros
{ /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/v0.9b/scripts/install-latest.rsc" dst-path="uvpn-menu-09.rsc" check-certificate=yes; /import file-name="uvpn-menu-09.rsc" }
```

В меню **Image** нажмите **Enter**, чтобы выбрать первый подходящий образ. По умолчанию выбран `1` (полный). Если по месту на диске и свободной ОЗУ подходит только UPX, подсказка покажет `Enter=2`. В меню **Disk number** нажмите **Enter** для первого доступного диска. Сначала идёт `Internal`, если места хватает, затем доступные для записи диски ext4, например `usb1-part1`. Для другого варианта введите его номер. **Для отмены введите `0`.**

Установщик скачивает только выбранный TAR на временный RAM-диск `uvpn09ram`. После распаковки и проверки образа установщик удаляет этот диск вместе с архивом. Контейнер, настройки и скрипты остаются на выбранном накопителе. Если служебная сеть занята, [выберите другую подсеть VETH](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Сеть-VETH#install). Дождитесь сообщения `Panel from LAN`.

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

[Установка из файлов](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.9b/version/0.9b/universal-vpn/README.md) · [Проверка роутера](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Подготовка-MikroTik) · [Внешний накопитель](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Установка#storage)

| Архитектура | Обычный образ | Образ UPX |
|---|---|---|
| ARMv7 (`arm`) | [ARMv7 TAR](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.9b/universal-vpn-core-armv7.tar) | [ARMv7 UPX TAR](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.9b/universal-vpn-core-armv7-upx.tar) |
| ARM64 (`arm64`) | [ARM64 TAR](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.9b/universal-vpn-core-arm64.tar) | [ARM64 UPX TAR](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.9b/universal-vpn-core-arm64-upx.tar) |

Перед импортом откройте [инструкцию для RAM-диска](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.9b/version/0.9b/universal-vpn/README.md). Сборка ARM64 рассчитана на страницы памяти ядра 4 КиБ.

[SHA-256](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.9b/SHA256SUMS) · [Сведения о сборке](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.9b/BUILD-INFO.json) · [Исходники Mihomo с патчами](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.9b/mihomo-v1.19.35-uvpnc-source.tar.gz) · [ARM64 meter2](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.9b/mihomo-meter-groups.patch) · [Сборка из исходников](experiments/ax3-lab/BUILD-0.9b.md)

[Изменения и обновление до 0.9b](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.9b) · [Импорт WARP](experiments/ax3-lab/WARP-IMPORT.md)

</details>

**[Открыть вики](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Русский)** · [Решение проблем](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Диагностика) · [Вернуть прямой доступ](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Отключение-и-удаление#disable) · [Что нового](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest)
