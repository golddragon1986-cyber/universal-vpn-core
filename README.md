<a name="english"></a>

# Universal VPN Core

**English** · [Русский](#русский)　|　[User guide](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/English) · [Download 0.8b](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.8b) · [What's new](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.8b/version/0.8b/universal-vpn/CHANGELOG.md)

Choose which devices and sites use a VPN on your **MikroTik router**. UvpnC runs Mihomo in a RouterOS container. Manage routes and DNS from one web panel, without installing a VPN app on each device.

[![One router sends the laptop through a VPN and the TV directly through the ISP](https://raw.githubusercontent.com/wiki/golddragon1986-cyber/universal-vpn-core/images/en/lan-routing.png)](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Personal-scenarios)

You supply the VPN subscription or server configuration. A new installation starts with a direct connection.

## Get started

| Your setup | First step |
|---|---|
| New installation | [Check your MikroTik](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Prepare-MikroTik), then [install from GitHub](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation) or [upload the files manually](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Manual-installation). |
| Running stock 0.77b | [Upgrade to 0.8b](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Upgrade) to keep your settings, subscriptions and traffic totals. |
| Older or custom build | [Back up and migrate](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Recovery-and-removal#migration) using the removal script for your installed image. |
| Already installed | [Connect your first server](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Quick-setup) and [check the route](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Route-diagnostics). |

**Requirements** · RouterOS 7.25.x with the `container` package, ARMv7 or ARM64. ARM64 requires 4 KiB kernel pages. Use a trusted LAN and keep a separate connection to WinBox.

<details>
<summary><strong>Fresh installation commands</strong> · Choose standard or UPX</summary>

[Complete the router checks](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Prepare-MikroTik) and save your backups first. These commands create a container and enable client DNS and routing after the startup checks. **Run one command only.** To update 0.77b, use the upgrade instructions below.

**Standard image** · Use this when storage permits. You need 256 MiB free disk space on ARMv7 or 320 MiB on ARM64. The installer prefers an external ext4 disk.

```routeros
{ :global uvpn08Package "plain"; /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/v0.8b/scripts/install-latest.rsc" dst-path="uvpn-install-08.rsc" check-certificate=yes; /import file-name="uvpn-install-08.rsc" }
```

**UPX image** · The archive is staged in RAM. ARMv7 needs 48 MiB disk and 96 MiB RAM free before download. ARM64 needs 81 MiB disk and 192 MiB RAM. Leave extra RAM for normal use.

```routeros
{ :global uvpn08Package "upx"; /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/v0.8b/scripts/install-latest.rsc" dst-path="uvpn-install-08.rsc" check-certificate=yes; /import file-name="uvpn-install-08.rsc" }
```

If the service subnet `172.31.41.0/24` is in use, [choose a different VETH network](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/VETH-network#install) before installation. Open the LAN address printed by the installer and follow [Quick setup](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Quick-setup).

</details>

<details>
<summary><strong>Upgrade stock 0.77b</strong> · Update the components or replace the image</summary>

Choose **one method before starting**. Save [both backups](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Backup-and-restore), finish any queued work and resolve the shared draft. VPN and DNS can be interrupted when components restart.

**Keep the image.** Allow 64 MiB free RAM and 64 MiB free storage, or 18 MiB storage for UPX. The router and container need GitHub access. Run this line in the MikroTik terminal.

```routeros
{ :local r [/tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/ba2f63a54f9a7286fe39980f01ad368eae6a42f1/scripts/prepare-components-08.rsc" output=user as-value check-certificate=yes]; :if ([:len ($r->"data")]!=8837) do={ :error "Incomplete script" }; :local run [:parse ($r->"data")]; $run }
```

Wait for `Ready`. In **Components → Локальные обновления** (Local updates), select **Проверить сборки** (Check builds). Compare both hashes with the terminal output. Install **Mihomo first**, wait for the successful start, then install **Rust panel**. [Screenshots and rollback](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Upgrade#components).

The panel will report 0.8b, the image stays on 0.77b or 0.77b-upx, and Mihomo still reports v1.19.35. Keep using the 0.77b routing and removal scripts.

**Replace the image and scripts.** Use the [full migration tool](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Upgrade#image) with Python, SSH and SFTP. It requires the original 0.77b files and will reject an installation that already has updated components.

</details>

## What you can do

- [Choose a built-in scenario](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Built-in-scenarios) to route all traffic, selected sites or everything outside your exceptions.
- [Give a device its own rules and DNS](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Personal-scenarios) while other devices keep the shared policy.
- [Trace a request](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Route-diagnostics) or inspect a live connection to find the rule and VPN server it used.

**Panel language** · Select **EN** at the top right for English or **RU** for Russian. [Language settings](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Change-language)

<details>
<summary><strong>Downloads and compatibility</strong> · ARMv7, ARM64 and upgrade tools</summary>

| Architecture | Standard image | UPX image |
|---|---:|---:|
| ARMv7 (`arm`) | [28.09 MiB](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/universal-vpn-core-armv7.tar) | [19.36 MiB](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/universal-vpn-core-armv7-upx.tar) |
| ARM64 (`arm64`, 4 KiB pages) | [28.72 MiB](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/universal-vpn-core-arm64.tar) | [20.85 MiB](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/universal-vpn-core-arm64-upx.tar) |

These are download sizes. Check [storage requirements](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Prepare-MikroTik) before extracting. Each image contains Alpine 3.25.1 and one patched Mihomo v1.19.35. The compressed variants use UPX 5.3.1.

- [Component preparation script](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/prepare-components-08.rsc) · [SHA-256](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/prepare-components-08.rsc.sha256)
- [Full migration ZIP](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/uvpnc-upgrade-0.77b-to-0.8b.zip) · [SHA-256](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/uvpnc-upgrade-0.77b-to-0.8b.zip.sha256)
- Technical notes in Russian — [Installer](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.8b/version/0.8b/universal-vpn/README.md), [personal scenarios](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.8b/experiments/ax3-lab/PERSONAL-SCENARIOS.md), [diagnostics](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.8b/experiments/ax3-lab/DIAGNOSTICS.md)
- Earlier installation guides in Russian — [0.77b](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.8b/version/0.77b/universal-vpn/README.md), [0.76b](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.8b/version/0.76b/universal-vpn/README.md), [0.75b](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.8b/version/0.75b/universal-vpn/README.md)

**Test coverage.** Component updates and rollback were tested on all four 0.77b images in QEMU. On a physical hAP ax³ running RouterOS 7.25.1, the project tested component staging and a full ARM64 image migration on USB, including rollback after a controlled failure.

</details>

[Release files](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.8b) · [Checksums](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/SHA256SUMS) · [Build information](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/BUILD-INFO.json) · [Mihomo source](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/mihomo-v1.19.35-uvpnc-source.tar.gz) · [Build instructions](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.8b/experiments/ax3-lab/BUILD-0.8b.md)

---

## Русский

[English](#english) · **Русский**　|　[Руководство](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Русский) · [Скачать 0.8b](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.8b) · [Что нового](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.8b/version/0.8b/universal-vpn/CHANGELOG.md)

Выберите, какие устройства и сайты будут работать через VPN на вашем **роутере MikroTik**. UvpnC запускает Mihomo в контейнере RouterOS. Маршруты и DNS настраиваются в одной веб-панели. Устанавливать приложение на каждое устройство не нужно.

[![Ноутбук выходит в интернет через VPN, а телевизор — через провайдера](https://raw.githubusercontent.com/wiki/golddragon1986-cyber/universal-vpn-core/images/lan-routing.png)](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Персональные-сценарии)

Для подключения понадобится своя VPN-подписка или конфигурация сервера. Сразу после установки трафик идёт напрямую.

### С чего начать

| Что у вас сейчас | Первый шаг |
|---|---|
| Устанавливаете впервые | [Проверьте MikroTik](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Подготовка-MikroTik), затем [установите из GitHub](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Установка) или [загрузите файлы вручную](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Ручная-установка). |
| Работает штатная 0.77b | [Обновитесь до 0.8b](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Обновление) с сохранением настроек, подписок и статистики. |
| Старая или изменённая сборка | [Сохраните копии и подготовьте переход](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Отключение-и-удаление#migration). Для удаления используйте скрипт установленного образа. |
| Контейнер уже работает | [Подключите сервер](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Быстрая-настройка) и [проверьте маршрут](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Диагностика-маршрутов). |

**Требования** · RouterOS 7.25.x с пакетом `container`, ARMv7 или ARM64. Для ARM64 нужны страницы памяти ядра 4 КиБ. Работайте из доверенной локальной сети и сохраните отдельный доступ через WinBox.

<details>
<summary><strong>Команды для чистой установки</strong> · Обычный образ или UPX</summary>

Сначала [проверьте роутер](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Подготовка-MikroTik) и сделайте резервные копии. Установщик создаст контейнер и после проверки запуска включит перенаправление DNS и маршрутизацию клиентов. **Выполните одну команду.** Для обновления 0.77b используйте следующий раздел.

**Обычный образ** · Выбирайте, если хватает места. Для ARMv7 нужно 256 МиБ на диске, для ARM64 — 320 МиБ. Приоритет у внешнего диска ext4.

```routeros
{ :global uvpn08Package "plain"; /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/v0.8b/scripts/install-latest.rsc" dst-path="uvpn-install-08.rsc" check-certificate=yes; /import file-name="uvpn-install-08.rsc" }
```

**Образ UPX** · Архив временно хранится в ОЗУ. До загрузки для ARMv7 нужны 48 МиБ на диске и 96 МиБ ОЗУ, для ARM64 — 81 МиБ и 192 МиБ соответственно. Для работы VPN оставьте запас памяти.

```routeros
{ :global uvpn08Package "upx"; /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/v0.8b/scripts/install-latest.rsc" dst-path="uvpn-install-08.rsc" check-certificate=yes; /import file-name="uvpn-install-08.rsc" }
```

Если сеть `172.31.41.0/24` занята, до запуска команды [задайте другую сеть VETH](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Сеть-VETH#install). После установки откройте адрес из отчёта и пройдите [быструю настройку](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Быстрая-настройка).

</details>

<details>
<summary><strong>Обновление с 0.77b</strong> · Замена компонентов или всего образа</summary>

До начала выберите **один способ**. Сохраните [обе резервные копии](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Резервная-копия), дождитесь завершения задач и примените или отмените общий черновик. Во время перезапуска возможен перерыв в работе VPN и DNS.

**Сохранить текущий образ.** Освободите 64 МиБ ОЗУ и 64 МиБ на диске, для UPX достаточно 18 МиБ на диске. Роутеру и контейнеру нужен доступ к GitHub. Выполните в терминале MikroTik одну строку.

```routeros
{ :local r [/tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/ba2f63a54f9a7286fe39980f01ad368eae6a42f1/scripts/prepare-components-08.rsc" output=user as-value check-certificate=yes]; :if ([:len ($r->"data")]!=8837) do={ :error "Incomplete script" }; :local run [:parse ($r->"data")]; $run }
```

Дождитесь `Ready`. Откройте **Компоненты → Локальные обновления → Проверить сборки**. Сверьте оба хеша с выводом терминала. Установите **сначала Mihomo**, дождитесь сообщения «Сборка запущена», затем установите **Панель Rust**. [Скриншоты и порядок отката](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Обновление#components).

Панель покажет 0.8b, образ останется 0.77b или 0.77b-upx, версия Mihomo — v1.19.35. Для маршрутизации и удаления сохраняйте скрипты 0.77b.

**Заменить образ и скрипты.** Используйте [утилиту полной миграции](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Обновление#image). Потребуются Python, SSH и SFTP. Утилита проверяет исходные файлы 0.77b и отклонит установку с уже обновлёнными компонентами.

</details>

### Что можно настроить

- [Выберите встроенный сценарий](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Сценарии), чтобы направить через VPN весь трафик, отдельные сайты или всё за пределами списка исключений.
- [Задайте устройству свои правила и DNS](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Персональные-сценарии). У остальных клиентов сохранится общий сценарий.
- [Проверьте маршрут](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Диагностика-маршрутов) по адресу сайта или откройте активное соединение, чтобы увидеть сработавшее правило и сервер.

**Язык панели** · В правом верхнем углу нажмите **RU** для русского языка или **EN** для английского. [Настройка языка](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Смена-языка)

<details>
<summary><strong>Файлы и совместимость</strong> · ARMv7, ARM64 и утилиты обновления</summary>

| Архитектура | Обычный образ | Образ UPX |
|---|---:|---:|
| ARMv7 (`arm`) | [28,09 МиБ](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/universal-vpn-core-armv7.tar) | [19,36 МиБ](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/universal-vpn-core-armv7-upx.tar) |
| ARM64 (`arm64`, страницы 4 КиБ) | [28,72 МиБ](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/universal-vpn-core-arm64.tar) | [20,85 МиБ](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/universal-vpn-core-arm64-upx.tar) |

Здесь указаны размеры архивов. До распаковки проверьте [место на диске](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Подготовка-MikroTik). В образ входит Alpine 3.25.1 и один экземпляр Mihomo v1.19.35 с патчами проекта. Для сжатия используется UPX 5.3.1.

- [Скрипт подготовки компонентов](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/prepare-components-08.rsc) · [SHA-256](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/prepare-components-08.rsc.sha256)
- [ZIP для полной замены образа](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/uvpnc-upgrade-0.77b-to-0.8b.zip) · [SHA-256](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/uvpnc-upgrade-0.77b-to-0.8b.zip.sha256)
- Техническая документация — [установщик](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.8b/version/0.8b/universal-vpn/README.md), [персональные сценарии](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.8b/experiments/ax3-lab/PERSONAL-SCENARIOS.md), [диагностика](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.8b/experiments/ax3-lab/DIAGNOSTICS.md)
- Инструкции для прошлых версий — [0.77b](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.8b/version/0.77b/universal-vpn/README.md), [0.76b](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.8b/version/0.76b/universal-vpn/README.md), [0.75b](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.8b/version/0.75b/universal-vpn/README.md)

**Проверки.** В QEMU проверили обновление и откат компонентов на всех четырёх образах 0.77b. На hAP ax³ с RouterOS 7.25.1 проверили подготовку компонентов и полную замену образа ARM64 на USB, включая откат после контрольной ошибки.

</details>

[Файлы релиза](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.8b) · [Контрольные суммы](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/SHA256SUMS) · [Сведения о сборках](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/BUILD-INFO.json) · [Исходники Mihomo](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/mihomo-v1.19.35-uvpnc-source.tar.gz) · [Сборка из исходников](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.8b/experiments/ax3-lab/BUILD-0.8b.md)
