<a name="english"></a>

<a name="universal-vpn-core"></a>

<p align="center"><strong>English</strong> &nbsp; / &nbsp; <a href="#русский">Русский</a> &nbsp; &nbsp; | &nbsp; &nbsp; <a href="#features">Features</a> &nbsp; &nbsp; <a href="https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/English">User guide</a></p>

# ![Universal VPN Core · VPN for MikroTik RouterOS](docs/images/cover-en.svg)

**Choose which devices and sites use the VPN.** UvpnC runs on your MikroTik router. Connect a server or subscription once, then set rules for the whole network or individual devices in the local web panel.

<p align="center"><a href="#install"><img src="docs/images/install-en.svg" alt="Fresh installation" width="178" height="44" align="middle"></a> &nbsp;<a href="https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Upgrade"><img src="docs/images/update-en.svg" alt="Update" width="140" height="44" align="middle"></a></p>

<a name="install"></a>

## Fresh installation on MikroTik

**[Illustrated installation guide](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation)** &nbsp; / &nbsp; [Download files](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest) &nbsp; / &nbsp; [Manual installation](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Manual-installation)

**New container only.** Already using UvpnC? [Check the upgrade path](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Upgrade#path).

> **IPv4 fallback.** New installations use Fail-open and the router’s DNS. If the container fails, traffic may go directly through the ISP. [Review emergency mode](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Core-status#guard) before installation.

1. **Prepare the router.** Save a RouterOS backup off the device and keep an independent WinBox connection from your LAN. [Check the architecture, Container package and permissions](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation#preflight).
2. **Check permissions** with `/system/device-mode/print`. Installation requires `container=yes` and `fetch=yes`. We recommend enabling `scheduler=yes` at the same time. If all three are enabled, skip this command.

   ```routeros
   /system/device-mode/update container=yes fetch=yes scheduler=yes
   ```

   Confirm on the router as instructed in the terminal. A software **Reboot** cancels the change. Check the permissions after restart. With the UvpnC scheduled task enabled, name and address changes run automatically. [When WinBox is needed](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation-profile#confirm).

3. **Check the network.** Verify [HTTPS access](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Prepare-MikroTik#access). If `172.31.41.0/24` is in use, [choose another subnet](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/VETH-network#install). Setup changes client routing and DNS. Check for an active WAN list member and a working RouterOS DNS resolver independent of the container. Restrict DNS to trusted networks before enabling `allow-remote-requests`.
4. **Choose the image.** Full uses less RAM. UPX uses less disk space. Check the minimums below and [estimate RAM under load](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation#ram-chart).

**Free resources before download.** Both limits must be met. For example, ARM64 Full needs at least **85 MiB on the selected drive** and **60 MiB of free RAM**.

| Architecture | Full · disk | Full · RAM | UPX · disk | UPX · RAM |
|---|---:|---:|---:|---:|
| ARMv7 (`arm`) | 85 MiB | 48 MiB | 50 MiB | 100 MiB |
| ARM64 (`arm64`) | 85 MiB | 60 MiB | 50 MiB | 120 MiB |
| x86¹ | 90 MiB | 192 MiB | 50 MiB | 256 MiB |
| x86-64¹ | 95 MiB | 192 MiB | 50 MiB | 256 MiB |

¹ x86 and x86-64 are experimental. Internal UPX installs need **16 MiB free immediately after extraction**. On x86-64 UPX allow more than 50 MiB. Keep space for filesystem overhead, subscriptions, GeoDAT and logs.

**ARM64 with 128 MiB of storage.** RouterOS typically leaves 90–91 MiB free. Full passes the disk check but leaves only about 12–13 MiB for data. With 15 MiB set aside for subscriptions and logs, UPX leaves about **43–44 MiB**. [Check disk space and RAM](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation#arm64-storage).

### Quick install from Docker Hub

Choose **one** installation method. This one downloads the image from Docker Hub and the scripts from GitHub. If a different registry is configured, use the GitHub option below. Check that `uvpn-hub.rsc` is unused in **Files**, then paste the line in **WinBox → New Terminal**.

```routeros
{ /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/main/scripts/install-dockerhub.rsc" dst-path="uvpn-hub.rsc" check-certificate=yes; /import file-name="uvpn-hub.rsc" }
```

### Alternative installation from GitHub Releases

The router downloads one TAR and the scripts from GitHub. In **Files**, check that `uvpn-menu.rsc` is unused. Run the command from your LAN in **WinBox → New Terminal**.

```routeros
{ /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/main/scripts/install-latest.rsc" dst-path="uvpn-menu.rsc" check-certificate=yes; /import file-name="uvpn-menu.rsc" }
```

**In both installers**, press `Enter` at each of the seven name prompts to keep the defaults, or [choose your own names](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation-profile#setup). Confirm the image and drive, then check the VETH address and gateway. Open the **Panel from LAN** address printed in the terminal.

**How the menu chooses.** It suggests Full if enough RAM is free and at least one drive fits Full. The internal drive comes first for the chosen image. To use internal storage when only an external drive fits Full, select UPX if the router meets both limits.

**Docker Hub.** After a successful install or a confirmed RouterOS component update, UvpnC sets `https://registry-1.docker.io` only if it can verify that the registry URL, username and password are empty. [Check registry settings](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Full-image-update#registry).

**Already using UvpnC?** [Update the panel](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Upgrade#components) for new controls. To update the operating system inside the container, [update Alpine packages](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Upgrade#alpine) or [replace the image](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Full-image-update#layers).

<details>
<summary><strong>Manual installation, checksums and source</strong></summary>

[Install from files](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Manual-installation) · [External storage](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation#storage) · [Release notes](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest)

**TAR archive** shows the download size. Click the size to download the image. **On disk** shows the estimated space used after extraction, excluding user data. Each file size is rounded up to the nearest 4 KiB block. The x86 and x86-64 builds are experimental.

| Architecture | Full · TAR archive | Full · on disk | UPX · TAR archive | UPX · on disk |
|---|---:|---:|---:|---:|
| ARMv7 | [28.16 MiB](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-armv7.tar) | 73.50 MiB | [19.64 MiB](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-armv7-upx.tar) | 26.73 MiB |
| ARM64 | [28.87 MiB](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-arm64.tar) | 78.11 MiB | [21.10 MiB](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-arm64-upx.tar) | 31.76 MiB |
| x86 | [29.00 MiB](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-386.tar) | 77.11 MiB | [22.27 MiB](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-386-upx.tar) | 31.83 MiB |
| x86-64 | [30.58 MiB](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-amd64.tar) | 84.75 MiB | [23.80 MiB](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-amd64-upx.tar) | 34.56 MiB |

Use the TAR, scripts and checksums from the same release.

[SHA-256](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/SHA256SUMS) · [Build info](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/BUILD-INFO.json) · [Mihomo source and patches](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest) · [Verify setup](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation#check)

</details>

### First sign-in and setup

1. Open the LAN address printed by the installer. To [create the first administrator](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Panel-access#first), get the one-time code in the MikroTik terminal. Keep the code private and set a separate panel password.
2. In [Quick setup](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Quick-setup), add a subscription or server. [Test it in the draft](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Quick-setup#test), enable the server and select it as **Main route**. Choose a scenario and [review DNS](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Quick-setup#dns).
3. Review the draft, apply it and [check the actual exit](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Route-diagnostics#monitor). If you only need VPN on one device, [assign a personal scenario](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Personal-scenarios).

<a name="features"></a>

## One network, two routes

The laptop sends every external site through Helsinki. The TV uses the VPN only for destinations on the block lists. For an unlisted site the two devices take different paths.

[![A MikroTik router sends laptop traffic to a VPN server in Helsinki and TV traffic directly to the ISP](docs/images/network-en.svg)](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Personal-scenarios)

**[Set up the laptop and TV](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Personal-scenarios)** &nbsp; / &nbsp; [Compare all four scenarios](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Built-in-scenarios)

The router follows the rules for each device. If a VPN server stops responding, UvpnC can [switch to a backup server](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Load-balancing#balance). [Follow a request through the router](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Traffic-flow).

<a name="panel"></a>

## Inside the web panel

**Overview** shows the active route, current traffic and router load. [Compare the last sample with the four-second average](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Traffic-chart#sample) or [compare two channels](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Traffic-chart#compare). The screenshot uses sample data. [Switch the language](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Change-language).

[![UvpnC Overview with sample traffic and a selective scenario](docs/images/panel-en.png)](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Traffic-chart)

| Task | Guide |
|---|---|
| Connect your VPN | UvpnC supports modern protocols such as VLESS, as well as subscriptions with their own scenarios.<br>[Add a subscription](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Subscriptions-and-connections#subscription) · [Activate a scenario](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Built-in-scenarios#activate) |
| Select sites | [Choose a built-in scenario](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Built-in-scenarios), [search MetaCubeX](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/GeoDAT) or [exclude one domain](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Rules-and-logs#example). |
| Share one scenario | [Import or export JSON](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Built-in-scenarios#json). Try the [Office example](https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/main/docs/examples/office-portal.json) for a single hostname. |
| Control access | [Set different permissions on two ports](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Panel-access#ports) and [choose an inactivity timeout](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Panel-access#idle). |
| Find a device | [Filter clients by route and scenario](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Clients-and-DNS#filters). Compare the draft with the option marked **Current**. |
| Control which devices a rule covers | [Choose rule participants](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Rules-and-logs#participants) and [set DNS priority](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Clients-and-DNS#order). |
| Understand traffic | Check [usage by IP](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Clients-and-DNS#statistics) and [totals by rule](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Rules-and-logs#traffic). |
| Compare channels | [Choose Cloudflare or WTnet on the router](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Channel-speed#source) and [compare the last ten runs](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Channel-speed#compare). |
| Manage RouterOS names | [Rename the container and its interfaces](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation-profile#edit), [restore names changed in WinBox](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation-profile#repair) or [check whether an existing installation supports editing](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation-profile#upgrade). |
| Check router health | [Run the eight configuration checks](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Route-diagnostics#configuration), [review rule conflicts](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Core-status#repair) and [configure fallback DNS](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Core-status#guard). |
| Diagnose a route | [Trace a request](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Route-diagnostics#trace) without contacting the site, then [inspect a live connection](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Route-diagnostics#monitor) to see the actual rule and exit. |
| Move to another router | [Create a portable backup](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Backup-and-restore#download) with MRS files and [restore managed routes and rules](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Backup-and-restore#restore). Create panel accounts and access restrictions on the new router. |

<details>
<summary><strong>Panel examples</strong> · Client filters, speed, installation profile and diagnostics</summary>

**Client filters.** Out of four clients, one laptop matches both Helsinki and All traffic via VPN. The filters leave the assignments in place.

![UvpnC · Laptop filtered by route and scenario](docs/images/clients-en.png)

**Router speed test.** Cloudflare can select a different measurement site for each route. For a common destination, choose WTnet.

![UvpnC · Cloudflare results for three routes](docs/images/speed-en.png)

**Installation profile.** Review each name before restarting. In this example the container becomes `office-vpn` and the bridge becomes `office-br`.

![UvpnC · Review seven RouterOS names](docs/images/profile-en.png)

**Configuration checks.** Here the container is running, but RouterOS monitoring has not been installed. [Set up Netwatch](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Core-status#guard) from Core settings.

![UvpnC · Eight checks with one warning about Netwatch](docs/images/health-en.png)

</details>

**[Open the wiki](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/English)** · [Troubleshooting](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Troubleshooting) · [Latest release](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest) · [Uninstall](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Recovery-and-removal#uninstall)

---

<a name="русский"></a>

<p align="center"><a href="#english">English</a> &nbsp; / &nbsp; <strong>Русский</strong> &nbsp; &nbsp; | &nbsp; &nbsp; <a href="#возможности">Возможности</a> &nbsp; &nbsp; <a href="https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Русский">Руководство</a></p>

## ![Universal VPN Core · VPN для MikroTik RouterOS](docs/images/cover-ru.svg)

**Выберите, каким устройствам и сайтам нужен VPN.** UvpnC работает на роутере MikroTik. Подключите сервер или подписку один раз, а затем задайте правила для всей сети или отдельных устройств в локальной веб-панели.

<p align="center"><a href="#установка"><img src="docs/images/install-ru.svg" alt="Чистая установка" width="178" height="44" align="middle"></a> &nbsp;<a href="https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Обновление"><img src="docs/images/update-ru.svg" alt="Обновление" width="140" height="44" align="middle"></a></p>

<a name="установка"></a>

## Чистая установка на MikroTik

**[Инструкция с иллюстрациями](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Установка)** &nbsp; / &nbsp; [Скачать файлы](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest) &nbsp; / &nbsp; [Установка вручную](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Ручная-установка)

**Только для нового контейнера.** Если UvpnC уже работает, [проверьте порядок обновления](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Обновление#path).

> **Аварийный режим IPv4.** При чистой установке включается Fail-open с DNS роутера. При отказе контейнера трафик может выйти напрямую через провайдера. До установки [проверьте условия аварийного режима](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Состояние-ядра#guard).

1. **Подготовьте роутер.** Сохраните копию RouterOS на компьютере. Оставьте отдельный доступ через WinBox из локальной сети. [Проверьте архитектуру, пакет Container и разрешения](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Установка#preflight).
2. **Проверьте разрешения** командой `/system/device-mode/print`. Для установки нужны `container=yes` и `fetch=yes`. Рекомендуем сразу разрешить `scheduler=yes`. Если все три уже включены, пропустите эту команду.

   ```routeros
   /system/device-mode/update container=yes fetch=yes scheduler=yes
   ```

   Подтвердите изменение на самом устройстве по подсказке в терминале. Обычная команда **Reboot** отменит изменение. После перезагрузки повторите проверку. Штатное задание UvpnC в планировщике автоматически применяет изменения имён и адресов. [Когда нужен WinBox](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Профиль-установки#confirm).

3. **Проверьте сеть.** Сверьте [доступ по HTTPS](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Подготовка-MikroTik#access). Если сеть `172.31.41.0/24` занята, [выберите другую подсеть](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Сеть-VETH#install). Установка меняет маршрутизацию и DNS клиентов. Проверьте активного участника списка WAN и работу DNS роутера без контейнера. До включения `allow-remote-requests` ограничьте доступ к DNS доверенными сетями.
4. **Выберите образ.** Full экономит ОЗУ, UPX занимает меньше места на диске. Сверьте минимумы в таблице и [оцените расход ОЗУ под нагрузкой](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Установка#ram-chart).

**Сколько места и ОЗУ нужно до загрузки.** Установщик проверяет оба показателя. Например, для ARM64 Full должно быть свободно не менее **85 МиБ на выбранном диске** и **60 МиБ ОЗУ**.

| Архитектура | Full · диск | Full · ОЗУ | UPX · диск | UPX · ОЗУ |
|---|---:|---:|---:|---:|
| ARMv7 (`arm`) | 85 МиБ | 48 МиБ | 50 МиБ | 100 МиБ |
| ARM64 (`arm64`) | 85 МиБ | 60 МиБ | 50 МиБ | 120 МиБ |
| x86¹ | 90 МиБ | 192 МиБ | 50 МиБ | 256 МиБ |
| x86-64¹ | 95 МиБ | 192 МиБ | 50 МиБ | 256 МиБ |

¹ Сборки x86 и x86-64 экспериментальные. Для UPX на внутреннем накопителе сразу после распаковки должно оставаться **не менее 16 МиБ**. Поэтому для x86-64 UPX понадобится больше 50 МиБ. Учтите место под файловую систему, подписки, GeoDAT и логи.

**ARM64 с накопителем 128 МиБ.** После установки RouterOS обычно свободно 90–91 МиБ. Full пройдёт проверку диска, но на данные останется около 12–13 МиБ. С UPX после резерва в 15 МиБ под подписки и логи останется около **43–44 МиБ**. [Проверить место на диске и ОЗУ](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Установка#arm64-storage).

### Быстрая установка из Docker Hub

Выберите **один** способ установки. Этот вариант загружает образ из Docker Hub, скрипты с GitHub. Если на роутере настроен другой реестр, используйте вариант с GitHub ниже. Проверьте в **Files**, что имя `uvpn-hub.rsc` свободно. Вставьте строку в **WinBox → New Terminal**.

```routeros
{ /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/main/scripts/install-dockerhub.rsc" dst-path="uvpn-hub.rsc" check-certificate=yes; /import file-name="uvpn-hub.rsc" }
```

### Альтернативная установка из GitHub Releases

Роутер скачает один архив TAR и скрипты с GitHub. Убедитесь, что имя `uvpn-menu.rsc` свободно в **Files**. Выполните команду из локальной сети в **WinBox → New Terminal**.

```routeros
{ /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/main/scripts/install-latest.rsc" dst-path="uvpn-menu.rsc" check-certificate=yes; /import file-name="uvpn-menu.rsc" }
```

**В обоих установщиках** сначала появятся семь запросов имён. Нажимайте `Enter`, чтобы оставить предложенные значения, или [задайте свои имена](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Профиль-установки#setup). Подтвердите образ и диск, затем проверьте адрес VETH и шлюз. Откройте адрес из строки **Panel from LAN**.

**Как выбирается образ.** Если хватает ОЗУ и Full помещается хотя бы на один диск, меню предложит Full. Для выбранного образа первым идёт подходящий внутренний накопитель. Если Full помещается только на внешний диск, для установки на внутренний выберите UPX, предварительно проверив оба порога.

**Docker Hub.** После успешной установки или подтверждённого обновления компонентов RouterOS UvpnC укажет `https://registry-1.docker.io`, только если удалось проверить, что адрес реестра, логин и пароль пусты. [Как проверить реестр](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Обновление-образа#registry).

**Контейнер уже установлен?** [Обновите панель](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Обновление#components), чтобы получить новые функции. Для обновления системы внутри контейнера [обновите пакеты Alpine](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Обновление#alpine) или [замените образ](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Обновление-образа#layers).

<details>
<summary><strong>Ручная установка, контрольные суммы и исходники</strong></summary>

[Установка из файлов](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Ручная-установка) · [Внешний накопитель](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Установка#storage) · [Описание выпуска](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest)

**Архив TAR** — размер загрузки. Нажмите на него, чтобы скачать образ. **На диске** — примерный размер файлов после распаковки без пользовательских данных. Размер каждого файла округлён вверх до ближайшего блока 4 КиБ. Сборки x86 и x86-64 экспериментальные.

| Архитектура | Full · архив TAR | Full · на диске | UPX · архив TAR | UPX · на диске |
|---|---:|---:|---:|---:|
| ARMv7 | [28,16 МиБ](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-armv7.tar) | 73,50 МиБ | [19,64 МиБ](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-armv7-upx.tar) | 26,73 МиБ |
| ARM64 | [28,87 МиБ](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-arm64.tar) | 78,11 МиБ | [21,10 МиБ](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-arm64-upx.tar) | 31,76 МиБ |
| x86 | [29,00 МиБ](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-386.tar) | 77,11 МиБ | [22,27 МиБ](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-386-upx.tar) | 31,83 МиБ |
| x86-64 | [30,58 МиБ](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-amd64.tar) | 84,75 МиБ | [23,80 МиБ](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/universal-vpn-core-amd64-upx.tar) | 34,56 МиБ |

Берите TAR, скрипты и контрольные суммы из одного выпуска.

[SHA-256](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/SHA256SUMS) · [Сведения о сборке](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest/download/BUILD-INFO.json) · [Исходники Mihomo и патчи](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest) · [Проверить установку](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Установка#check)

</details>

### Первый вход и настройка

1. Откройте адрес из строки `Panel from LAN`. Для [создания первого администратора](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Доступ-к-панели#first) получите одноразовый код в терминале MikroTik. Храните код в секрете и задайте отдельный пароль панели.
2. В [мастере настройки](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Быстрая-настройка) добавьте подписку или сервер. [Проверьте соединение в черновике](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Быстрая-настройка#test), включите сервер и выберите его в поле **Основной маршрут**. Задайте сценарий и [проверьте DNS](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Быстрая-настройка#dns).
3. Проверьте общий черновик, примените его и [посмотрите фактический выход](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Диагностика-маршрутов#monitor). Если VPN нужен только одному устройству, [назначьте ему персональный сценарий](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Персональные-сценарии).

<a name="возможности"></a>

## Одна сеть, два маршрута

Ноутбук открывает все внешние сайты через Хельсинки. Телевизор использует VPN только для сайтов из списков блокировок. На схеме показан запрос к сайту вне этих списков.

[![MikroTik направляет трафик ноутбука через VPN-сервер в Хельсинки, а телевизора — через провайдера](docs/images/network-ru.svg)](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Персональные-сценарии)

**[Настроить ноутбук и телевизор](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Персональные-сценарии)** &nbsp; / &nbsp; [Сравнить четыре сценария](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Сценарии)

Роутер применяет правила для каждого устройства. Если VPN-сервер перестанет отвечать, UvpnC может [переключиться на запасной](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Балансировка#balance). [Как запрос проходит от устройства до сайта](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Как-идёт-трафик).

<a name="панель"></a>

## Веб-панель

На **Главной** видны действующий маршрут, скорость и нагрузка на роутер. На графике можно [сравнить замер со средним за четыре секунды](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/График-трафика#sample) или [сопоставить два канала](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/График-трафика#compare). На снимке учебные данные. [Сменить язык](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Смена-языка).

[![Главная UvpnC с учебными данными и выборочным сценарием](docs/images/panel-ru.png)](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/График-трафика)

| Задача | Что открыть |
|---|---|
| Подключить свой VPN | UvpnC поддерживает современные протоколы, включая VLESS, а также подписки и их сценарии.<br>[Добавить подписку](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Подписки-и-соединения#subscription) · [Включить сценарий](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Сценарии#activate) |
| Выбрать сайты | [Сравните встроенные сценарии](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Сценарии), [найдите категорию MetaCubeX](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Наборы-GeoDAT) или [добавьте исключение для домена](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Проверка-маршрута#example). |
| Перенести один сценарий | [Импортируйте или экспортируйте JSON](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Сценарии#json). В [примере Office](https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/main/docs/examples/office-portal.json) одно правило для конкретного домена. |
| Ограничить доступ к панели | [Задайте разные права на двух портах](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Доступ-к-панели#ports) и [настройте автовыход](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Доступ-к-панели#idle). |
| Найти устройство | [Отберите клиентов по маршруту и сценарию](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Клиенты-и-DNS#filters). Сравните черновик с назначением **Сейчас**. |
| Применить правило к нескольким устройствам | [Выберите участников правила](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Проверка-маршрута#participants) и [задайте приоритет DNS](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Клиенты-и-DNS#order). |
| Узнать расход трафика | Сравните [статистику по IP](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Клиенты-и-DNS#statistics) и [трафик по правилам](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Проверка-маршрута#traffic). |
| Сравнить каналы | [Выберите Cloudflare или WTnet для замера с роутера](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Скорость-каналов#source) и [сравните последние десять замеров](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Скорость-каналов#compare). |
| Настроить имена в RouterOS | [Переименуйте контейнер и интерфейсы](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Профиль-установки#edit), [верните имена после правки в WinBox](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Профиль-установки#repair) или [проверьте доступность редактора](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Профиль-установки#upgrade). |
| Проверить роутер | [Запустите восемь проверок](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Диагностика-маршрутов#configuration), [разберите конфликты правил](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Состояние-ядра#repair) и [настройте резервный DNS](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Состояние-ядра#guard). |
| Проверить маршрут | [Рассчитайте путь запроса](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Диагностика-маршрутов#trace) без обращения к сайту. В [активном соединении](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Диагностика-маршрутов#monitor) посмотрите правило и фактический выход. |
| Перенести настройки | [Сохраните переносимую копию](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Резервная-копия#download) с файлами MRS и [восстановите маршруты и правила UvpnC](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Резервная-копия#restore). Учётные записи и ограничения доступа задайте на новом роутере. |

<details>
<summary><strong>Примеры в панели</strong> · Фильтры клиентов, скорость, профиль установки и диагностика</summary>

**Фильтры клиентов.** Из четырёх устройств только ноутбук использует Хельсинки и сценарий «Всё через VPN». Фильтрация сохраняет назначения устройств.

![UvpnC · Поиск ноутбука по маршруту и сценарию](docs/images/clients-ru.png)

**Замер с роутера.** Для разных маршрутов Cloudflare может выбрать разные узлы. Для сравнения на одном сервере выберите WTnet.

![UvpnC · Cloudflare для трёх маршрутов](docs/images/speed-ru.png)

**Профиль установки.** Перед перезапуском проверьте каждую замену. В примере контейнер получит имя `office-vpn`, а мост — `office-br`.

![UvpnC · Проверка семи имён RouterOS](docs/images/profile-ru.png)

**Проверка конфигурации.** В этом примере контейнер работает, но в RouterOS ещё нет контроля Netwatch. Его можно [установить из панели](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Состояние-ядра#guard).

![UvpnC · Восемь проверок и одно замечание о Netwatch](docs/images/health-ru.png)

</details>

**[Открыть вики](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Русский)** · [Диагностика](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Диагностика) · [Последний релиз](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/latest) · [Удаление](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Отключение-и-удаление#uninstall)
