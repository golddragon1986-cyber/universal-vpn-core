<a name="english"></a>

<a name="universal-vpn-core"></a>

<p align="center"><strong>English</strong> &nbsp; / &nbsp; <a href="#русский">Русский</a> &nbsp; &nbsp; | &nbsp; &nbsp; <a href="#features">Features</a> &nbsp; &nbsp; <a href="https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/English">User guide</a></p>

# ![Universal VPN Core · VPN for MikroTik RouterOS](docs/images/cover-en.svg)

**Choose which sites and devices use your VPN.** UvpnC runs Mihomo in a RouterOS container. Add a subscription or server in the local web panel. Your devices don’t need separate VPN apps.

<p align="center"><a href="#install"><img src="docs/images/install-en.svg" alt="Fresh installation" width="196" height="44" align="middle"></a> &nbsp; <a href="https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Upgrade">Update</a></p>

<a name="install"></a>

## Updating from 0.9b or 0.91b

Back up your settings. In **Components**, check versions and install **Panel 0.92b**. Restart the container in RouterOS once to enable low-storage updates. Check versions again and install **Mihomo v1.19.36 · UvpnC 0.92b**, even if the core version number already matches. VPN sessions reconnect. Settings, saved traffic totals and the base image version are retained. [Check free space and rollback options](version/0.92b/universal-vpn/README.md).

## Fresh installation on MikroTik

**[Open the illustrated guide](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation)** &nbsp; / &nbsp; [Download files](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest) &nbsp; / &nbsp; [Install manually](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Manual-installation)

1. **Prepare the router.** Save a RouterOS backup and keep a separate WinBox connection from your LAN. [Check the architecture, Container package and permissions](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation#preflight).
2. **Check the network.** Review [HTTPS access](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Prepare-MikroTik#access). If `172.31.41.0/24` is in use, [choose a VETH subnet](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/VETH-network#install). Setup changes client routing and DNS.
3. **Choose the image.** Full uses less RAM. UPX uses less disk space. Compare the free resources before download, then [estimate RAM under load](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation#ram-chart).

| Image | Free disk | Free RAM |
|---|---:|---:|
| ARMv7 (`arm`) · Full | 85 MiB | 48 MiB |
| ARMv7 (`arm`) · UPX | 50 MiB | 100 MiB |
| ARM64 (`arm64`) · Full | 85 MiB | 60 MiB |
| ARM64 (`arm64`) · UPX | 50 MiB | 120 MiB |
| x86 · Full (experimental) | 90 MiB | 192 MiB |
| x86 · UPX (experimental) | 50 MiB | 256 MiB |
| x86-64 · Full (experimental) | 95 MiB | 192 MiB |
| x86-64 · UPX (experimental) | 50 MiB | 256 MiB |

The table lists free space before download with the current installer. Allow extra space for subscriptions, GeoDAT and logs. On internal storage, UPX also requires 16 MiB free after extraction. The installer bundled with 0.91b retains its original limits.

**For a new container only.** Check that `uvpn-menu.rsc` is unused in **Files**. Paste this line into **WinBox → New Terminal**.

```routeros
{ /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/main/scripts/install-latest.rsc" dst-path="uvpn-menu.rsc" check-certificate=yes; /import file-name="uvpn-menu.rsc" }
```

If an older command failed with `too big field size` at 0 KiB, use the line above. It downloads the menu directly and keeps certificate verification enabled.

In **Image** and **Disk number**, check the highlighted defaults. Press `Enter` for the first eligible option, enter a different number or press `0` to cancel. Only the selected archive is staged in RAM and removed after verification.

> **[Quick setup](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Quick-setup)**<br>Open the address printed after `Panel from LAN`. [Add and test a server](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Quick-setup#vpn), enable it, choose it as **Main route** and apply a **Scenario**. With `DIRECT` selected, traffic stays on your ISP.

<details>
<summary><strong>Manual installation, checksums and source</strong></summary>

[Install from files](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Manual-installation) · [External storage](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation#storage) · [Release instructions](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/README.md)

| Architecture | Full | UPX |
|---|---|---|
| ARMv7 | [armv7.tar](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-armv7.tar) | [armv7-upx.tar](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-armv7-upx.tar) |
| ARM64 | [arm64.tar](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-arm64.tar) | [arm64-upx.tar](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-arm64-upx.tar) |
| x86 (experimental) | [386.tar](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-386.tar) | [386-upx.tar](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-386-upx.tar) |
| x86-64 (experimental) | [amd64.tar](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-amd64.tar) | [amd64-upx.tar](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-amd64-upx.tar) |

Use one release for the TAR, scripts and checksums. ARM64 images target 4 KiB kernel pages.

[SHA-256](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/SHA256SUMS) · [Build info](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/BUILD-INFO.json) · [Mihomo source and patches](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest) · [Validation](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/VALIDATION.md)

</details>

<a name="features"></a>

## One network, two routes

The laptop sends every external site through Helsinki. The TV uses the VPN only for destinations on the block lists. For an unlisted site the two devices take different paths.

[![A MikroTik router sends laptop traffic to a VPN server in Helsinki and TV traffic directly to the ISP](docs/images/network-en.svg)](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Personal-scenarios)

**[Set up the laptop and TV](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Personal-scenarios)** &nbsp; / &nbsp; [Compare all four scenarios](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Built-in-scenarios)

### How it works

RouterOS sends selected clients and destinations over VETH. Inside the container, **REDIRECT handles new IPv4 TCP connections** except DNS and service addresses. **UDP uses TUN with GSO.** Mihomo applies the client policy and scenario. The main route can be a VPN server or a [load balancer](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Load-balancing). [Follow the traffic path →](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Traffic-flow)

### In the web panel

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

**[Open the wiki](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/English)** · [Troubleshooting](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Troubleshooting) · [Latest release](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest)

---

<a name="русский"></a>

<p align="center"><a href="#english">English</a> &nbsp; / &nbsp; <strong>Русский</strong> &nbsp; &nbsp; | &nbsp; &nbsp; <a href="#возможности">Возможности</a> &nbsp; &nbsp; <a href="https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Русский">Руководство</a></p>

## ![Universal VPN Core · VPN для MikroTik RouterOS](docs/images/cover-ru.svg)

**Выберите, каким устройствам и сайтам нужен VPN.** UvpnC запускает Mihomo в контейнере RouterOS. Добавьте подписку или сервер в веб-панели роутера. Устанавливать приложение на каждый телефон, ноутбук и телевизор не нужно.

<p align="center"><a href="#установка"><img src="docs/images/install-ru.svg" alt="Чистая установка" width="196" height="44" align="middle"></a> &nbsp; <a href="https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Обновление">Обновление</a></p>

<a name="установка"></a>

## Обновление с 0.9b или 0.91b

Сохраните резервную копию. В разделе **Компоненты** проверьте версии и установите **Панель 0.92b**. Один раз перезапустите контейнер в RouterOS, чтобы включить обновления при нехватке места. Снова проверьте версии и установите **Mihomo v1.19.36 · UvpnC 0.92b**, даже если номер ядра уже совпадает. VPN-соединения переподключатся. Настройки, накопленные суммы трафика и версия базового образа сохранятся. [Свободное место и варианты отката](version/0.92b/universal-vpn/README.md).

## Чистая установка на MikroTik

**[Инструкция с иллюстрациями](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Установка)** &nbsp; / &nbsp; [Скачать файлы](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest) &nbsp; / &nbsp; [Установка вручную](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Ручная-установка)

1. **Подготовьте роутер.** Сохраните копию RouterOS и отдельный доступ через WinBox из LAN. [Проверьте архитектуру, пакет Container и разрешения](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Установка#preflight).
2. **Проверьте сеть.** Сверьте [настройки HTTPS](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Подготовка-MikroTik#access). Если сеть `172.31.41.0/24` занята, [выберите подсеть VETH](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Сеть-VETH#install). Установка меняет маршрутизацию и DNS клиентов.
3. **Выберите образ.** Full экономит ОЗУ, UPX занимает меньше места на диске. Сверьте свободные ресурсы до загрузки и [оцените ОЗУ под нагрузкой](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Установка#ram-chart).

| Образ | Свободно на диске | Свободно ОЗУ |
|---|---:|---:|
| ARMv7 (`arm`) · Full | 85 МиБ | 48 МиБ |
| ARMv7 (`arm`) · UPX | 50 МиБ | 100 МиБ |
| ARM64 (`arm64`) · Full | 85 МиБ | 60 МиБ |
| ARM64 (`arm64`) · UPX | 50 МиБ | 120 МиБ |
| x86 · Full (экспериментально) | 90 МиБ | 192 МиБ |
| x86 · UPX (экспериментально) | 50 МиБ | 256 МиБ |
| x86-64 · Full (экспериментально) | 95 МиБ | 192 МиБ |
| x86-64 · UPX (экспериментально) | 50 МиБ | 256 МиБ |

В таблице указано свободное место перед загрузкой в текущем установщике. Оставьте дополнительное место для подписок, GeoDAT и журналов. После распаковки UPX на внутреннем накопителе должно остаться не менее 16 МиБ. В установщике из выпуска 0.91b сохранены прежние пороги.

**Только для нового контейнера.** Убедитесь, что имя `uvpn-menu.rsc` свободно в **Files**. Вставьте строку в **WinBox → New Terminal**.

```routeros
{ /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/main/scripts/install-latest.rsc" dst-path="uvpn-menu.rsc" check-certificate=yes; /import file-name="uvpn-menu.rsc" }
```

Если старая команда выдала `too big field size` при 0 КиБ, используйте строку выше. Она скачивает меню напрямую с проверкой сертификата.

В меню **Image** и **Disk number** сверьте предложенные образ и диск. Клавиша `Enter` выбирает первый подходящий вариант. Для другого варианта введите его номер, для отмены — `0`. Установщик загрузит один архив в ОЗУ и удалит его после проверки.

> **[Первое подключение](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Быстрая-настройка)**<br>Откройте адрес из строки `Panel from LAN`. [Добавьте и проверьте сервер](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Быстрая-настройка#vpn), включите его, выберите в поле **Основной маршрут** и примените **Сценарий**. При `DIRECT` трафик продолжит идти через провайдера.

<details>
<summary><strong>Ручная установка, контрольные суммы и исходники</strong></summary>

[Установка из файлов](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Ручная-установка) · [Внешний накопитель](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Установка#storage) · [Инструкция выпуска](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/README.md)

| Архитектура | Full | UPX |
|---|---|---|
| ARMv7 | [armv7.tar](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-armv7.tar) | [armv7-upx.tar](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-armv7-upx.tar) |
| ARM64 | [arm64.tar](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-arm64.tar) | [arm64-upx.tar](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-arm64-upx.tar) |
| x86 (экспериментально) | [386.tar](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-386.tar) | [386-upx.tar](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-386-upx.tar) |
| x86-64 (экспериментально) | [amd64.tar](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-amd64.tar) | [amd64-upx.tar](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-amd64-upx.tar) |

Берите TAR, скрипты и контрольные суммы из одного выпуска. Образы ARM64 рассчитаны на страницы ядра 4 КиБ.

[SHA-256](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/SHA256SUMS) · [Сведения о сборке](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/BUILD-INFO.json) · [Исходники Mihomo и патчи](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest) · [Проверки](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/VALIDATION.md)

</details>

<a name="возможности"></a>

## Одна сеть, два маршрута

Ноутбук открывает все внешние сайты через Хельсинки. Телевизор использует VPN только для сайтов из списков блокировок. На схеме показан запрос к сайту вне этих списков.

[![MikroTik направляет трафик ноутбука через VPN-сервер в Хельсинки, а телевизора — через провайдера](docs/images/network-ru.svg)](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Персональные-сценарии)

**[Настроить ноутбук и телевизор](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Персональные-сценарии)** &nbsp; / &nbsp; [Сравнить четыре сценария](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Сценарии)

### Как это работает

RouterOS передаёт выбранный трафик по VETH. В контейнере **REDIRECT обрабатывает новые TCP-соединения IPv4**, кроме DNS и служебных адресов. **UDP проходит через TUN с GSO.** Mihomo учитывает политику клиента и сценарий. Основным маршрутом может быть сервер или [балансировщик](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Балансировка). [Проследить путь трафика →](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Как-идёт-трафик)

### В веб-панели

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

**[Открыть вики](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Русский)** · [Диагностика](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Диагностика) · [Последний релиз](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest)
