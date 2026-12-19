<a name="english"></a>

# Universal VPN Core

**English** · [Русский](#русский)　|　**[↓ Install 0.82b](#install)** · [User guide](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/English) · [Download 0.82b](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.82b) · [What's new](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.82b/version/0.82b/universal-vpn/CHANGELOG.md)

Choose which devices and sites use a VPN on your **MikroTik router**. UvpnC runs Mihomo in a RouterOS container. Manage routes and DNS from one web panel, without installing a VPN app on each device.

[![One router sends the laptop through a VPN and the TV directly through the ISP](https://raw.githubusercontent.com/wiki/golddragon1986-cyber/universal-vpn-core/images/en/lan-routing.png)](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Personal-scenarios)

<a name="install"></a>

## Install UvpnC 0.82b

[0.82b installation and update guide (Russian)](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.82b/version/0.82b/universal-vpn/README.md) · [Router checklist](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Prepare-MikroTik)

**Upgrade from 0.81b**

Back up the panel and RouterOS. Wait for the queue to finish and resolve any pending changes. In **Components**, check for available versions. In the **Panel** row, select **0.82b · GitHub** and click **Update**. The panel restarts. Mihomo keeps running, and the image version stays the same. Your settings, subscriptions and traffic totals are preserved. Use **Roll back** in the same row to restore the previous panel.

**Before deleting a subscription**, check the confirmation dialog. Deletion now includes its connections, scenarios, dedicated balancers and scenario tasks. The shared pool and other subscriptions are preserved.

**Upgrade from 0.8b**

Back up the panel and RouterOS. Wait for the queue to finish and resolve any pending changes. Run this command in the RouterOS terminal from your LAN.

```routeros
{ :local r [/tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/v0.82b/scripts/prepare-components-082.rsc" output=user as-value check-certificate=yes]; :if (($r->"status")!="finished") do={ :error "Download failed" }; :local run [:parse ($r->"data")]; $run }
```

Wait for **Ready**. Open **Components → Local updates → Check builds**, compare the hash and install only the **Rust panel**. Your panel will show 0.82b. This keeps the original image, subscriptions, settings, traffic totals and running Mihomo. For rollback, select **Components → Panel → Roll back**.

For 0.77b, first [update both components to 0.8b](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.8b). Older and custom installations need a separate migration.

**New installation**

**Before you start**

- Check RouterOS 7.25.x on ARMv7 or ARM64. ARM64 requires 4 KiB kernel pages.
- Enable the `container` package and check `container=yes` and `fetch=yes` in device mode.
- Use a trusted LAN and keep a separate connection to WinBox.

Back up your router. If `172.31.41.0/24` is in use, [choose another VETH subnet](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/VETH#install) first. The installer enables client DNS redirection and routing after checking the container.

In **WinBox → New Terminal**, run **one** of the commands below.

### Standard image

Use this when storage permits. You need 256 MiB free disk space on ARMv7 or 320 MiB on ARM64. The installer prefers an external ext4 disk.

```routeros
{ :global uvpn082Package "plain"; /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/v0.82b/scripts/install-latest.rsc" dst-path="uvpn-install-082.rsc" check-certificate=yes; /import file-name="uvpn-install-082.rsc" }
```

### UPX image

The archive is staged in RAM. ARMv7 needs 48 MiB disk and 96 MiB RAM free before download. ARM64 needs 81 MiB disk and 192 MiB RAM. Leave extra RAM for normal use.

```routeros
{ :global uvpn082Package "upx"; /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/v0.82b/scripts/install-latest.rsc" dst-path="uvpn-install-082.rsc" check-certificate=yes; /import file-name="uvpn-install-082.rsc" }
```

**After installation**, open the LAN address printed by the installer. [Add your subscription or server](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Quick-setup) and [verify the route](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Route-diagnostics). Traffic goes directly through your ISP until you select a VPN route.

---

## What you can do

- [Choose a built-in scenario](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Built-in-scenarios) to route all traffic, selected sites or everything outside your exceptions.
- [Give a device its own rules and DNS](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Personal-scenarios) while other devices keep the shared policy.
- [Trace a request](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Route-diagnostics) or inspect a live connection to find the rule and VPN server it used.

**Panel language** · Select **EN** at the top right for English or **RU** for Russian. [Language settings](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Change-language)

<details>
<summary><strong>Downloads and compatibility</strong> · ARMv7, ARM64 and upgrade tools</summary>

| Architecture | Standard image | UPX image |
|---|---:|---:|
| ARMv7 (`arm`) | [28.12 MiB](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.82b/universal-vpn-core-armv7.tar) | [19.38 MiB](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.82b/universal-vpn-core-armv7-upx.tar) |
| ARM64 (`arm64`, 4 KiB pages) | [28.75 MiB](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.82b/universal-vpn-core-arm64.tar) | [20.87 MiB](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.82b/universal-vpn-core-arm64-upx.tar) |

These are download sizes. Check [storage requirements](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Prepare-MikroTik) before extracting. Each image contains Alpine 3.25.1 and one patched Mihomo v1.19.35. The compressed variants use UPX 5.3.1.

- [Panel update 0.8b → 0.82b](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.82b/prepare-components-082.rsc)
- [0.77b → 0.8b](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.8b)
- Technical notes in Russian — [Installer](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.82b/version/0.82b/universal-vpn/README.md), [personal scenarios](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.82b/experiments/ax3-lab/PERSONAL-SCENARIOS.md), [diagnostics](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.82b/experiments/ax3-lab/DIAGNOSTICS.md)
- Earlier installation guides in Russian — [0.77b](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.82b/version/0.77b/universal-vpn/README.md), [0.76b](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.82b/version/0.76b/universal-vpn/README.md), [0.75b](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.82b/version/0.75b/universal-vpn/README.md)

</details>

[Release files](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.82b) · [Checksums](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.82b/SHA256SUMS) · [Build information](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.82b/BUILD-INFO.json) · [Mihomo source](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.82b/mihomo-v1.19.35-uvpnc-source.tar.gz) · [Build instructions](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.82b/experiments/ax3-lab/BUILD-0.82b.md)

---

## Русский

[English](#english) · **Русский**　|　**[↓ Установить 0.82b](#установка)** · [Руководство](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Русский) · [Скачать 0.82b](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.82b) · [Что нового](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.82b/version/0.82b/universal-vpn/CHANGELOG.md)

Выберите, какие устройства и сайты будут работать через VPN на вашем **роутере MikroTik**. UvpnC запускает Mihomo в контейнере RouterOS. Маршруты и DNS настраиваются в одной веб-панели. Устанавливать приложение на каждое устройство не нужно.

[![Ноутбук выходит в интернет через VPN, а телевизор — через провайдера](https://raw.githubusercontent.com/wiki/golddragon1986-cyber/universal-vpn-core/images/lan-routing.png)](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Персональные-сценарии)

<a name="установка"></a>

## Установка UvpnC 0.82b

[Установка и обновление 0.82b](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.82b/version/0.82b/universal-vpn/README.md) · [Подготовка MikroTik](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Подготовка-MikroTik)

**Обновление с 0.81b**

Сохраните резервные копии панели и RouterOS. Дождитесь окончания операций, примените или отмените черновик. Откройте **Компоненты → Проверить доступные версии**. В строке **Панель** выберите **0.82b · GitHub** и нажмите **Обновить**. Панель перезапустится. Mihomo продолжит работу. Образ, подписки, настройки и накопленный учёт трафика сохранятся. Для отката нажмите **Вернуть** в той же строке.

**Перед удалением подписки** проверьте состав удаления в окне подтверждения. Теперь вместе с ней удаляются её соединения, сценарии, собственные балансировщики и задачи этих сценариев. Общий пул и другие подписки сохраняются.

**Обновление с 0.8b**

Сохраните резервные копии панели и RouterOS. Дождитесь окончания операций, примените или отмените черновик. В терминале RouterOS из локальной сети выполните одну команду.

```routeros
{ :local r [/tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/v0.82b/scripts/prepare-components-082.rsc" output=user as-value check-certificate=yes]; :if (($r->"status")!="finished") do={ :error "Download failed" }; :local run [:parse ($r->"data")]; $run }
```

Дождитесь сообщения **Ready**. В разделе **Компоненты → Локальные обновления → Проверить сборки** сверьте хеш и установите только **Панель Rust**. Версия панели станет 0.82b. Образ, подписки, настройки, накопленные счётчики и ядро сохранятся. Для отката выберите **Компоненты → Панель → Вернуть**.

Для 0.77b сначала [обновите оба компонента до 0.8b](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.8b). Для ранних и сторонних сборок нужен отдельный перенос.

**Чистая установка**

**Перед установкой**

- Проверьте версию RouterOS 7.25.x и архитектуру ARMv7 или ARM64. Для ARM64 нужны страницы памяти ядра 4 КиБ.
- Включите пакет `container` и проверьте разрешения `container=yes` и `fetch=yes` в режиме устройства.
- Работайте из доверенной локальной сети и сохраните отдельный доступ через WinBox.

Сохраните резервную копию роутера. Если сеть `172.31.41.0/24` занята, сначала [задайте другую подсеть VETH](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Сеть-VETH#install). После проверки контейнера установщик включит перенаправление DNS и маршрутизацию клиентов.

В **WinBox → New Terminal** выполните **одну** из команд ниже.

### Обычный образ

Выбирайте, если хватает места. Для ARMv7 нужно 256 МиБ на диске, для ARM64 — 320 МиБ. Приоритет у внешнего диска ext4.

```routeros
{ :global uvpn082Package "plain"; /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/v0.82b/scripts/install-latest.rsc" dst-path="uvpn-install-082.rsc" check-certificate=yes; /import file-name="uvpn-install-082.rsc" }
```

### Образ UPX

Архив временно хранится в ОЗУ. До загрузки для ARMv7 нужны 48 МиБ на диске и 96 МиБ ОЗУ, для ARM64 — 81 МиБ и 192 МиБ соответственно. Для работы VPN оставьте запас памяти.

```routeros
{ :global uvpn082Package "upx"; /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/v0.82b/scripts/install-latest.rsc" dst-path="uvpn-install-082.rsc" check-certificate=yes; /import file-name="uvpn-install-082.rsc" }
```

**После установки** откройте адрес панели из отчёта. [Добавьте подписку или сервер](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Быстрая-настройка) и [проверьте маршрут](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Диагностика-маршрутов). Пока вы не выберете VPN, трафик идёт через провайдера.

---

### Что можно настроить

- [Выберите встроенный сценарий](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Сценарии), чтобы направить через VPN весь трафик, отдельные сайты или всё за пределами списка исключений.
- [Задайте устройству свои правила и DNS](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Персональные-сценарии). У остальных клиентов сохранится общий сценарий.
- [Проверьте маршрут](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Диагностика-маршрутов) по адресу сайта или откройте активное соединение, чтобы увидеть сработавшее правило и сервер.

**Язык панели** · В правом верхнем углу нажмите **RU** для русского языка или **EN** для английского. [Настройка языка](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Смена-языка)

<details>
<summary><strong>Файлы и совместимость</strong> · ARMv7, ARM64 и утилиты обновления</summary>

| Архитектура | Обычный образ | Образ UPX |
|---|---:|---:|
| ARMv7 (`arm`) | [28,12 МиБ](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.82b/universal-vpn-core-armv7.tar) | [19,38 МиБ](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.82b/universal-vpn-core-armv7-upx.tar) |
| ARM64 (`arm64`, страницы 4 КиБ) | [28,75 МиБ](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.82b/universal-vpn-core-arm64.tar) | [20,87 МиБ](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.82b/universal-vpn-core-arm64-upx.tar) |

Здесь указаны размеры архивов. До распаковки проверьте [место на диске](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Подготовка-MikroTik). В образ входит Alpine 3.25.1 и один экземпляр Mihomo v1.19.35 с патчами проекта. Для сжатия используется UPX 5.3.1.

- [Обновление панели 0.8b → 0.82b](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.82b/prepare-components-082.rsc)
- [0.77b → 0.8b](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.8b)
- Техническая документация — [установщик](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.82b/version/0.82b/universal-vpn/README.md), [персональные сценарии](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.82b/experiments/ax3-lab/PERSONAL-SCENARIOS.md), [диагностика](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.82b/experiments/ax3-lab/DIAGNOSTICS.md)
- Инструкции для прошлых версий — [0.77b](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.82b/version/0.77b/universal-vpn/README.md), [0.76b](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.82b/version/0.76b/universal-vpn/README.md), [0.75b](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.82b/version/0.75b/universal-vpn/README.md)

</details>

[Файлы релиза](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.82b) · [Контрольные суммы](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.82b/SHA256SUMS) · [Сведения о сборках](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.82b/BUILD-INFO.json) · [Исходники Mihomo](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.82b/mihomo-v1.19.35-uvpnc-source.tar.gz) · [Сборка из исходников](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.82b/experiments/ax3-lab/BUILD-0.82b.md)
