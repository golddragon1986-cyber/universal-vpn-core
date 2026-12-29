<a name="english"></a>

<a name="universal-vpn-core"></a>

<p align="center"><strong>English</strong> &nbsp; / &nbsp; <a href="#русский">Русский</a> &nbsp; &nbsp; | &nbsp; &nbsp; <a href="#features">Features</a> &nbsp; &nbsp; <a href="https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/English">User guide</a></p>

# ![Universal VPN Core · VPN for MikroTik RouterOS](docs/images/cover-en.svg)

**Choose which sites and devices use your VPN.** UvpnC runs Mihomo in a RouterOS container. Add a subscription or server in the local web panel. Your devices don’t need separate VPN apps.

<p align="center"><a href="#install"><img src="docs/images/install-en.svg" alt="Fresh installation" width="178" height="44" align="middle"></a> &nbsp;<a href="https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Upgrade"><img src="docs/images/update-en.svg" alt="Update" width="140" height="44" align="middle"></a></p>

<a name="install"></a>

**[0.95rc · Release candidate](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.95rc)** · [RC installation and first sign-in](version/0.95rc/universal-vpn/README.md)

From **0.93b or 0.93b Fix 1**, back up your settings, update **Panel** to [0.94b](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.94b) under **Components** and reload the page. Select **0.95rc** explicitly and update **Container image**. The intermediate container is optional. The RC uses three layers on GitHub and Docker Hub. The commands and size table below refer to 0.94b. Docker Hub aliases `latest` and `upx` remain on 0.93b.

## Fresh installation on MikroTik

**[Open the illustrated guide](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation)** &nbsp; / &nbsp; [Download files](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest) &nbsp; / &nbsp; [Install manually](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Manual-installation)

1. **Prepare the router.** Save a RouterOS backup and keep a separate WinBox connection from your LAN. [Check the architecture, Container package and permissions](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation#preflight).
2. **Check the network.** Review [HTTPS access](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Prepare-MikroTik#access). If `172.31.41.0/24` is in use, [choose a VETH subnet](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/VETH-network#install). Setup changes client routing and DNS.
3. **Choose the image.** Full uses less RAM. UPX uses less disk space. Check the installation requirements below, then [estimate RAM under load](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation#ram-chart).

**Minimum requirements before download.** The installer checks both free space on the selected drive and free RAM on the router. For example, ARM64 Full needs at least **85 MiB of free disk space** and **60 MiB of free RAM**.

| Architecture | Full · disk | Full · RAM | UPX · disk | UPX · RAM |
|---|---:|---:|---:|---:|
| ARMv7 (`arm`) | 85 MiB | 48 MiB | 50 MiB | 100 MiB |
| ARM64 (`arm64`) | 85 MiB | 60 MiB | 50 MiB | 120 MiB |
| x86¹ | 90 MiB | 192 MiB | 50 MiB | 256 MiB |
| x86-64¹ | 95 MiB | 192 MiB | 50 MiB | 256 MiB |

¹ Experimental x86 and x86-64 builds. Leave extra room for subscriptions, GeoDAT and logs. Internal UPX installs need **16 MiB free immediately after extraction**. [Compare archive and installed sizes](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation#sizes) or [check space for an update](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Upgrade#space).

**ARM64 with 128 MiB.** RouterOS uses about 38 MiB on the reference routers, leaving **90–91 MiB free**. With 15 MiB reserved for data, Full leaves about **3–4 MiB** and UPX about **45–46 MiB**. [Check your free space](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation#arm64-storage).

**ARM image 0.9b with panel 0.92b.** [Two steps in Components](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Full-image-update#two-steps) — install panel 0.94b, reload and check for updates under **Container image**. Confirm the 0.94b image from Docker Hub. It includes Mihomo.

**Already running UvpnC?** [Update the panel or core](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Upgrade#components) to keep your base image. To replace the entire image, [check USB space and available RAM first](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Full-image-update#resources).

### Quick install from Docker Hub

**For a new container only.** Choose one installation method. Check that `uvpn-hub.rsc` is unused in **Files**, then paste this line into **WinBox → New Terminal**.

```routeros
{ /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/main/scripts/install-dockerhub.rsc" dst-path="uvpn-hub.rsc" check-certificate=yes; /import file-name="uvpn-hub.rsc" }
```

Choose **Full** or **UPX**, then the installation disk. Press `Enter` to accept a suggested option or `0` to cancel. RouterOS detects the architecture and pulls the matching [public image from Docker Hub](https://hub.docker.com/r/golddragon86/universal-vpn-core/tags) without a login. The compressed layer goes to a temporary RAM disk. The installer releases it after extraction and checks the image ID before starting the container. Open the address shown after **Panel from LAN**.

The router needs `container=yes`, `fetch=yes` and HTTPS access to Docker Hub and `raw.githubusercontent.com` for the setup scripts. If another registry is configured, use the GitHub option below.

### Alternative installation from GitHub Releases

Check that `uvpn-menu.rsc` is unused in **Files**. Run this command in **WinBox → New Terminal** for a fresh installation.

```routeros
{ /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/main/scripts/install-latest.rsc" dst-path="uvpn-menu.rsc" check-certificate=yes; /import file-name="uvpn-menu.rsc" }
```

If an older command failed with `too big field size` at 0 KiB, use the line above. It downloads the menu directly and keeps certificate verification enabled.

In **Image** and **Disk number**, check the highlighted defaults. Press `Enter` for the first eligible option, enter a different number or press `0` to cancel. Only the selected archive is staged in RAM and removed after verification.

> **[Quick setup](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Quick-setup)**<br>Open the address printed after `Panel from LAN`. [Add and test a server](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Quick-setup#vpn), enable it, choose it as **Main route** and apply a **Scenario**. With `DIRECT` selected, traffic stays on your ISP.

<details>
<summary><strong>Manual installation, checksums and source</strong></summary>

[Install from files](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Manual-installation) · [External storage](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation#storage) · [Release notes](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest)

**TAR archive** shows the download size. Click the size to download the image. **On disk** shows the estimated space used after extraction, excluding user data. Each file size is rounded up to the nearest 4 KiB block. The x86 and x86-64 builds are experimental.

| Architecture | Full · TAR archive | Full · on disk | UPX · TAR archive | UPX · on disk |
|---|---:|---:|---:|---:|
| ARMv7 | [25.67 MiB](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-armv7.tar) | 67.73 MiB | [17.88 MiB](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-armv7-upx.tar) | 24.97 MiB |
| ARM64 | [26.39 MiB](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-arm64.tar) | 72.25 MiB | [19.34 MiB](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-arm64-upx.tar) | 29.99 MiB |
| x86 | [26.47 MiB](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-386.tar) | 71.21 MiB | [20.33 MiB](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-386-upx.tar) | 29.90 MiB |
| x86-64 | [27.94 MiB](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-amd64.tar) | 78.31 MiB | [21.75 MiB](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-amd64-upx.tar) | 32.51 MiB |

Use the TAR, scripts and checksums from the same release.

[SHA-256](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/SHA256SUMS) · [Build info](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/BUILD-INFO.json) · [Mihomo source and patches](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest) · [Verify setup](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation#check)

</details>

<a name="features"></a>

## One network, two routes

The laptop sends every external site through Helsinki. The TV uses the VPN only for destinations on the block lists. For an unlisted site the two devices take different paths.

[![A MikroTik router sends laptop traffic to a VPN server in Helsinki and TV traffic directly to the ISP](docs/images/network-en.svg)](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Personal-scenarios)

**[Set up the laptop and TV](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Personal-scenarios)** &nbsp; / &nbsp; [Compare all four scenarios](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Built-in-scenarios)

### How it works

You choose a scenario for the whole network or for one device. The router uses its rules to decide which sites to reach **through the VPN** and which to reach **directly**. If your VPN server stops responding, the router can [switch to a backup server](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Load-balancing#balance). [Follow a request from your device to a site](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Traffic-flow).

### In the web panel

| Goal | Use the panel |
|---|---|
| Connect your VPN | UvpnC supports modern protocols such as VLESS, as well as subscriptions with their own scenarios.<br>[Add a subscription](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Subscriptions-and-connections#subscription) · [Activate a scenario](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Built-in-scenarios#activate) |
| Select sites | [Choose a built-in scenario](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Built-in-scenarios), [search MetaCubeX](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/GeoDAT) or [exclude one domain](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Rules-and-logs#example). |
| Set a policy per device | [Find the client by DHCP](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Clients-and-DNS#dhcp), assign a [personal scenario](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Personal-scenarios) and [check DNS](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Clients-and-DNS#dns). |
| Check traffic by device | [Open client statistics](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Clients-and-DNS#statistics), select an IP and view its active connections. Usage stays with the IP if another device receives it. |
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

<p align="center"><a href="#установка"><img src="docs/images/install-ru.svg" alt="Чистая установка" width="178" height="44" align="middle"></a> &nbsp;<a href="https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Обновление"><img src="docs/images/update-ru.svg" alt="Обновление" width="140" height="44" align="middle"></a></p>

<a name="установка"></a>

**[0.95rc · Предварительный выпуск](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.95rc)** · [Установка RC и первый вход](version/0.95rc/universal-vpn/README.md)

С **0.93b или 0.93b Fix 1** сохраните резервную копию, обновите в «Компонентах» только **панель** до [0.94b](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.94b) и перезагрузите страницу. Нажмите «Выбрать версию», выберите **0.95rc** и обновите **образ контейнера**. Промежуточный контейнер устанавливать не требуется. В 0.95rc на GitHub и Docker Hub используются три слоя. Команды и таблица размеров ниже относятся к 0.94b. Теги Docker Hub `latest` и `upx` остаются на 0.93b.

## Чистая установка на MikroTik

**[Инструкция с иллюстрациями](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Установка)** &nbsp; / &nbsp; [Скачать файлы](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest) &nbsp; / &nbsp; [Установка вручную](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Ручная-установка)

1. **Подготовьте роутер.** Сохраните копию RouterOS и отдельный доступ через WinBox из LAN. [Проверьте архитектуру, пакет Container и разрешения](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Установка#preflight).
2. **Проверьте сеть.** Сверьте [настройки HTTPS](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Подготовка-MikroTik#access). Если сеть `172.31.41.0/24` занята, [выберите подсеть VETH](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Сеть-VETH#install). Установка меняет маршрутизацию и DNS клиентов.
3. **Выберите образ.** Full экономит ОЗУ, UPX занимает меньше места на диске. Проверьте требования к установке по таблице и [оцените расход ОЗУ под нагрузкой](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Установка#ram-chart).

**Минимальные требования перед загрузкой образа.** Установщик проверяет свободное место на выбранном диске и свободную оперативную память роутера. Например, для ARM64 Full нужно не менее **85 МиБ на диске** и **60 МиБ ОЗУ**.

| Архитектура | Full · диск | Full · ОЗУ | UPX · диск | UPX · ОЗУ |
|---|---:|---:|---:|---:|
| ARMv7 (`arm`) | 85 МиБ | 48 МиБ | 50 МиБ | 100 МиБ |
| ARM64 (`arm64`) | 85 МиБ | 60 МиБ | 50 МиБ | 120 МиБ |
| x86¹ | 90 МиБ | 192 МиБ | 50 МиБ | 256 МиБ |
| x86-64¹ | 95 МиБ | 192 МиБ | 50 МиБ | 256 МиБ |

¹ Сборки x86 и x86-64 экспериментальные. Оставьте дополнительное место для подписок, GeoDAT и логов. Для UPX на внутреннем накопителе сразу после распаковки должно оставаться **не менее 16 МиБ**. [Размеры архива и файлов образа](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Установка#sizes)  /  [Место для обновления](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Обновление#space).

**ARM64 с накопителем 128 МиБ.** На проверенных роутерах RouterOS занимает около 38 МиБ. По умолчанию свободно **90–91 МиБ**. Если оставить 15 МиБ на данные, с Full останется примерно **3–4 МиБ**, с UPX — **45–46 МиБ**. [Проверить свободное место](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Установка#arm64-storage).

**Образ 0.9b с панелью 0.92b на ARM.** [Два шага в «Компонентах»](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Обновление-образа#two-steps) — установите панель 0.94b, обновите страницу и нажмите **Образ контейнера → Проверить / обновить образ**. Подтвердите переход на 0.94b с Docker Hub. Mihomo входит в образ.

**UvpnC уже установлен?** Чтобы сохранить базовый образ, [обновите панель или ядро](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Обновление#components). Для замены всего образа [проверьте место на USB и запас ОЗУ](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Обновление-образа#resources).

### Быстрая установка из Docker Hub

**Только для нового контейнера.** Выберите один способ установки. Убедитесь, что имя `uvpn-hub.rsc` свободно в **Files**, и вставьте строку в **WinBox → New Terminal**.

```routeros
{ /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/main/scripts/install-dockerhub.rsc" dst-path="uvpn-hub.rsc" check-certificate=yes; /import file-name="uvpn-hub.rsc" }
```

Выберите **Full** или **UPX**, затем диск. Нажмите `Enter`, чтобы принять предложенный вариант, или `0` для отмены. RouterOS определит архитектуру и скачает подходящий [публичный образ из Docker Hub](https://hub.docker.com/r/golddragon86/universal-vpn-core/tags) без авторизации. Сжатый слой загружается на временный RAM-диск. После распаковки установщик освобождает его и сверяет идентификатор образа перед запуском. Откройте адрес из строки **Panel from LAN**.

Понадобятся `container=yes`, `fetch=yes` и доступ по HTTPS к Docker Hub и `raw.githubusercontent.com` для загрузки скриптов. Если на роутере уже настроен другой реестр, используйте вариант с GitHub ниже.

### Альтернативная установка из GitHub Releases

Убедитесь, что имя `uvpn-menu.rsc` свободно в **Files**. Для чистой установки выполните команду в **WinBox → New Terminal**.

```routeros
{ /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/main/scripts/install-latest.rsc" dst-path="uvpn-menu.rsc" check-certificate=yes; /import file-name="uvpn-menu.rsc" }
```

Если старая команда выдала `too big field size` при 0 КиБ, используйте строку выше. Она скачивает меню напрямую с проверкой сертификата.

В меню **Image** и **Disk number** сверьте предложенные образ и диск. Клавиша `Enter` выбирает первый подходящий вариант. Для другого варианта введите его номер, для отмены — `0`. Установщик загрузит один архив в ОЗУ и удалит его после проверки.

> **[Первое подключение](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Быстрая-настройка)**<br>Откройте адрес из строки `Panel from LAN`. [Добавьте и проверьте сервер](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Быстрая-настройка#vpn), включите его, выберите в поле **Основной маршрут** и примените **Сценарий**. При `DIRECT` трафик продолжит идти через провайдера.

<details>
<summary><strong>Ручная установка, контрольные суммы и исходники</strong></summary>

[Установка из файлов](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Ручная-установка) · [Внешний накопитель](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Установка#storage) · [Описание выпуска](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest)

**Архив TAR** — размер загрузки. Нажмите на него, чтобы скачать образ. **На диске** — примерный размер файлов после распаковки без пользовательских данных. Размер каждого файла округлён вверх до ближайшего блока 4 КиБ. Сборки x86 и x86-64 экспериментальные.

| Архитектура | Full · архив TAR | Full · на диске | UPX · архив TAR | UPX · на диске |
|---|---:|---:|---:|---:|
| ARMv7 | [25,67 МиБ](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-armv7.tar) | 67,73 МиБ | [17,88 МиБ](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-armv7-upx.tar) | 24,97 МиБ |
| ARM64 | [26,39 МиБ](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-arm64.tar) | 72,25 МиБ | [19,34 МиБ](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-arm64-upx.tar) | 29,99 МиБ |
| x86 | [26,47 МиБ](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-386.tar) | 71,21 МиБ | [20,33 МиБ](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-386-upx.tar) | 29,90 МиБ |
| x86-64 | [27,94 МиБ](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-amd64.tar) | 78,31 МиБ | [21,75 МиБ](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-amd64-upx.tar) | 32,51 МиБ |

Берите TAR, скрипты и контрольные суммы из одного выпуска.

[SHA-256](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/SHA256SUMS) · [Сведения о сборке](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/BUILD-INFO.json) · [Исходники Mihomo и патчи](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest) · [Проверить установку](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Установка#check)

</details>

<a name="возможности"></a>

## Одна сеть, два маршрута

Ноутбук открывает все внешние сайты через Хельсинки. Телевизор использует VPN только для сайтов из списков блокировок. На схеме показан запрос к сайту вне этих списков.

[![MikroTik направляет трафик ноутбука через VPN-сервер в Хельсинки, а телевизора — через провайдера](docs/images/network-ru.svg)](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Персональные-сценарии)

**[Настроить ноутбук и телевизор](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Персональные-сценарии)** &nbsp; / &nbsp; [Сравнить четыре сценария](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Сценарии)

### Как это работает

Вы выбираете сценарий для всей сети или отдельного устройства. По его правилам роутер определяет, какие сайты открывать **через VPN**, а какие — **напрямую**. Если VPN-сервер перестанет отвечать, роутер может [переключиться на запасной](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Балансировка#balance). [Как запрос проходит от устройства до сайта](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Как-идёт-трафик).

### В веб-панели

| Задача | Что открыть в панели |
|---|---|
| Подключить свой VPN | UvpnC поддерживает современные протоколы, включая VLESS, а также подписки и их сценарии.<br>[Добавить подписку](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Подписки-и-соединения#subscription) · [Включить сценарий](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Сценарии#activate) |
| Выбрать сайты | [Сравните встроенные сценарии](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Сценарии), [найдите категорию MetaCubeX](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Наборы-GeoDAT) или [добавьте исключение для домена](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Проверка-маршрута#example). |
| Настроить одно устройство | [Найдите клиента в DHCP](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Клиенты-и-DNS#dhcp), назначьте [персональный сценарий](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Персональные-сценарии) и [проверьте DNS](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Клиенты-и-DNS#dns). |
| Узнать расход трафика | [Откройте статистику клиентов](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Клиенты-и-DNS#statistics), выберите IP и посмотрите активные соединения. Если адрес получит другое устройство, счётчик останется у IP. |
| Сравнить серверы | [Измерьте скорость одного канала или всех включённых каналов](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Скорость-каналов). Перед запуском оцените расход трафика. |
| Проверить маршрут | [Рассчитайте путь запроса](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Диагностика-маршрутов#trace) без обращения к сайту. В [активном соединении](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Диагностика-маршрутов#monitor) посмотрите правило и фактический выход. |
| Оценить ресурсы | Проверьте [пиковый расход ОЗУ](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Состояние-ядра), [место для Xray и sing-box](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Установка#extra-clients) и [сохраните копию настроек](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Резервная-копия). |

<details>
<summary><strong>Посмотреть панель</strong> · Трафик, маршрут и нагрузка на роутер</summary>

![Главная UvpnC с учебными данными и выборочным сценарием](docs/images/panel-ru.png)

Для [смены языка панели](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Смена-языка) нажмите **EN** или **RU** в правом верхнем углу.

</details>

**[Открыть вики](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Русский)** · [Диагностика](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Диагностика) · [Последний релиз](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest)
