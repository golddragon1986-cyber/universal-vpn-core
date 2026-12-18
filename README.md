# Universal VPN Core

**[Русский](#русский) · [English](#english)**　|　[Вики](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Home) · [English wiki](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/English)

## Русский

Контейнер VPN для MikroTik RouterOS на ARMv7 и ARM64. [Текущий выпуск 0.8b](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.8b).

[Сменить язык панели](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Смена-языка) · [Пошаговое обновление](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Обновление) · [Быстрая настройка](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Быстрая-настройка) · [Персональные сценарии](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Персональные-сценарии) · [Диагностика](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Диагностика-маршрутов)

В правом верхнем углу панели нажмите **EN** для английского языка или **RU** для русского. Браузер запомнит выбор.

## Обновление с 0.77b через «Компоненты»

**Основной способ для штатной 0.77b — одна команда в терминале MikroTik и две кнопки в панели.** На компьютере ничего устанавливать не нужно. Поддерживаются ARMv7 и ARM64, обычные сборки и UPX. Настройки, подписки и накопительная статистика остаются на месте.

Сохраните резервную копию. Подключитесь из LAN, дождитесь завершения задач и примените или отмените черновик. Роутеру и контейнеру нужен доступ к GitHub. Для подготовки требуется от 64 МиБ свободной ОЗУ. Для новых файлов оставьте на диске с контейнером 64 МиБ для обычного варианта или 18 МиБ для UPX.

**1. Подготовьте обновление.** Выполните в терминале RouterOS и дождитесь сообщения `Ready`.

```routeros
{ :local r [/tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/ba2f63a54f9a7286fe39980f01ad368eae6a42f1/scripts/prepare-components-08.rsc" output=user as-value check-certificate=yes]; :if ([:len ($r->"data")]!=8837) do={ :error "Incomplete script" }; :local run [:parse ($r->"data")]; $run }
```

Команда определит вариант по ID образа, скачает официальный TAR 0.8b в оперативную память контейнера и проверит SHA-256 архива и обоих файлов. Действующие программы продолжают работать. Терминал покажет два коротких хеша для сверки с кнопками.

**2. Установите компоненты.** Откройте **Компоненты → Локальные обновления → Проверить сборки**. Сначала нажмите «Установить» у **Mihomo**. VPN-соединения прервутся на время перезапуска. Дождитесь сообщения «Сборка запущена», затем нажмите «Установить» у **Панели Rust**. Если интерфейс не обновился, перезагрузите страницу.

**3. Проверьте результат.** На главной «Панель» должна показывать **0.8b**, «Образ» останется **0.77b** или **0.77b-upx**. Номер Mihomo по-прежнему **v1.19.35**, обновились патчи. Для включения и отключения маршрутизации и удаления сохраняйте скрипты **0.77b**.

При неудачном запуске супервизор автоматически возвращает предыдущую сборку этого компонента. Если обновление остановилось после первого шага установки, у уже обновлённого компонента доступна кнопка «Вернуть». Перед возвратом к 0.77b снимите персональные назначения, если успели их создать.

[Скрипт подготовки](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/prepare-components-08.rsc) · [SHA-256 скрипта](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/prepare-components-08.rsc.sha256)

### Если нужна замена всего образа

Для перехода на образ **0.8b** с заменой скриптов RouterOS и маркера установки используйте [отдельный ZIP](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/uvpnc-upgrade-0.77b-to-0.8b.zip) · [SHA-256](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/uvpnc-upgrade-0.77b-to-0.8b.zip.sha256) · [Инструкция и восстановление](scripts/upgrade08/README.md). Для этого варианта нужны Python, SSH и SFTP. При ошибке до завершения операции утилита возвращает весь предыдущий комплект.

Выберите один из двух способов до начала обновления. ZIP проверяет исходные файлы 0.77b и отклонит уже обновлённые компоненты. Для версий до 0.77b и нестандартных сборок автоматический переход не поддерживается.

> [!IMPORTANT]
> `install-latest.rsc` и команды в разделе «Чистая установка» предназначены для новой установки. Не запускайте их для обновления. Оба способа перехода добавлены после публикации исходного комплекта.

[Установка и удаление 0.8b](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.8b/version/0.8b/universal-vpn/README.md) · [Инструкция для 0.77b](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.8b/version/0.77b/universal-vpn/README.md) · [Инструкция для 0.76b](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.8b/version/0.76b/universal-vpn/README.md) · [Инструкция для 0.75b](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.8b/version/0.75b/universal-vpn/README.md)

## Новое в 0.8b

- **[Персональные сценарии](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.8b/experiments/ax3-lab/PERSONAL-SCENARIOS.md).** Назначайте отдельным клиентам и сетям свои правила, маршруты и DNS. Задачи выполняются один раз для всей группы с этим сценарием. Общие правила панели для неё не применяются.
- **[Диагностика](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.8b/experiments/ax3-lab/DIAGNOSTICS.md).** Трассировщик показывает возможные пути даже по одному полю. Монитор активных соединений показывает сработавшие правила и фактическую цепочку выходов Mihomo. Доступны фильтры по клиенту, назначению, портам и транспорту.
- **Клиенты.** Добавляйте адреса из DHCP. Кнопка «Обновить» сверяет сети LAN и пробросы панели с RouterOS, применяет изменения через очередь и показывает отчёт.
- **Статистика и редакторы.** Счётчики TCP и UDP учитывают завершённые соединения. Из отчёта можно открыть нужное правило или сценарий. У балансировщика разделены ссылки на профиль подписки и использующий его сценарий.

[Полный список изменений](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.8b/version/0.8b/universal-vpn/CHANGELOG.md)

## Выбор образа

В комплект входят четыре образа для ARM32 и ARM64, обычные и сжатые UPX 5.3.1. Базовая система — Alpine Linux 3.25.1. Внутри один Mihomo v1.19.35 с патчами REALITY, BitTorrent, учёта трафика и DNS. Дополнительные VPN-клиенты в образ не включены. После чистой установки активен DIRECT, список подписок пуст.

| Архитектура RouterOS | Обычный TAR | TAR с UPX |
|---|---:|---:|
| ARM32 (`arm`, ARMv7) | [28,09 МиБ](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/universal-vpn-core-armv7.tar) | [19,36 МиБ](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/universal-vpn-core-armv7-upx.tar) |
| ARM64 (`arm64`, страницы 4 КиБ) | [28,72 МиБ](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/universal-vpn-core-arm64.tar) | [20,85 МиБ](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/universal-vpn-core-arm64-upx.tar) |

В таблице указан размер скачиваемого файла. При установке дополнительно нужно место для распаковки и данных.

## Чистая установка из GitHub

Для новой установки подготовьте пустой каталог. Если у вас версия до 0.77b, сохраните резервные копии панели и RouterOS и удалите прежнюю установку её собственным скриптом.

На RouterOS 7.25.x проверьте пакет `container`, режим устройства (`container=yes`, `fetch=yes`), время, DNS и доступ к GitHub. Проверьте списки интерфейсов LAN и WAN, доступность сети FakeIP `198.18.0.0/16` и портов 8443 и 19091. Работайте из доверенной LAN. Если `www-ssl` уже настроена, сначала прочитайте [требования к роутеру](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.8b/version/0.8b/universal-vpn/README.md).

По умолчанию контейнер получает `172.31.41.2/24`, шлюз — `172.31.41.1`. При необходимости [задайте свою сеть VETH](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.8b/version/0.8b/universal-vpn/README.md#выбор-сети-veth) до запуска. Выполните **одну** команду в терминале MikroTik. Архитектура определяется автоматически.

**Обычный образ** предпочтителен для внешнего диска ext4. Перед загрузкой нужно 256 МиБ места для ARM32 или 320 МиБ для ARM64.

```routeros
{ :global uvpn08Package "plain"; /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/v0.8b/scripts/install-latest.rsc" dst-path="uvpn-install-08.rsc" check-certificate=yes; /import file-name="uvpn-install-08.rsc" }
```

**UPX** сначала проверяет внутренний накопитель и загружает TAR на временный диск в ОЗУ. Перед загрузкой для ARM32 нужно 48 МиБ места и 96 МиБ свободной ОЗУ, для ARM64 — 81 МиБ места и 192 МиБ ОЗУ. Для работы VPN с подписками и правилами оставьте дополнительную память.

```routeros
{ :global uvpn08Package "upx"; /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/v0.8b/scripts/install-latest.rsc" dst-path="uvpn-install-08.rsc" check-certificate=yes; /import file-name="uvpn-install-08.rsc" }
```

Дождитесь сообщения об успешной установке. С устройства в LAN откройте указанный в терминале адрес панели, например `http://192.168.88.1:19091/`. В «Быстрой настройке» добавьте подписку или соединение, выберите основной маршрут, сценарий, DNS и клиентов.

## Проверка перехода

На всех четырёх вариантах 0.77b в QEMU проверены установка через API «Компонентов», работа панели и ядра 0.8b и возврат прежних сборок. На hAP ax³ с RouterOS 7.25.1 проверены загрузка и распаковка во временный каталог. Полную замену образа через ZIP проверили на том же роутере с ARM64 на USB, включая контролируемый отказ и автоматический откат.

## Документация и файлы

[Ручная установка и удаление](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.8b/version/0.8b/universal-vpn/README.md) · [Контрольные суммы исходного комплекта](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/SHA256SUMS) · [Сведения о сборках](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/BUILD-INFO.json) · [Исходники Mihomo](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/mihomo-v1.19.35-uvpnc-source.tar.gz) · [Сборка из исходников](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.8b/experiments/ax3-lab/BUILD-0.8b.md)

---

## English

**[English guide](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/English) · [Upgrade from 0.77b](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Upgrade) · [Fresh installation](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation) · [Panel language](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Change-language) · [Русский](#русский)**

Universal VPN Core runs a single patched Mihomo instance in a MikroTik RouterOS container on ARMv7 and ARM64. [Current release 0.8b](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.8b). Select **EN** at the top right of the panel to switch to English. Select **RU** to return to Russian. Your browser remembers the setting.

### Upgrade stock 0.77b through Components

The recommended path for standard and UPX builds on both architectures is **one RouterOS command and two panel actions**. It preserves settings, subscriptions and cumulative traffic statistics. No computer-side installation is required.

[Back up the panel and router](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Backup-and-restore) first. Connect over a trusted LAN independently of the VPN. Wait for tasks to finish and resolve any pending draft. Both router and container need GitHub access. Allow at least 64 MiB free RAM and 64 MiB free disk space on the container volume, or 18 MiB disk space for UPX.

**1. Stage the update.** In the MikroTik terminal, run the entire line and wait for `Ready`.

```routeros
{ :local r [/tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/ba2f63a54f9a7286fe39980f01ad368eae6a42f1/scripts/prepare-components-08.rsc" output=user as-value check-certificate=yes]; :if ([:len ($r->"data")]!=8837) do={ :error "Incomplete script" }; :local run [:parse ($r->"data")]; $run }
```

The script identifies the image, downloads the matching official 0.8b TAR into RAM and verifies the archive and both programs using SHA-256. The running binaries remain active. Compare the two short hashes printed in the terminal with the panel buttons.

**2. Install both components.** Open **Components → Локальные обновления** (Local updates) and select **Проверить сборки** (Check builds). **Install Mihomo first** using **Установить**. Connections are interrupted during restart. Wait for **Сборка запущена** (Build started), then install **Rust panel**. Refresh the browser if necessary.

**3. Verify the versions.** Under **Overview → System**, the panel should show **0.8b**. The image remains **0.77b** or **0.77b-upx**. The patched core retains the upstream version **v1.19.35**. Keep the **0.77b scripts** for routing and removal.

If the new program fails to start, the supervisor attempts to restore its previous build. For a partially completed upgrade, use **Вернуть** (Roll back) on the upgraded component. Remove personal client assignments before reverting to 0.77b.

[Preparation script](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/prepare-components-08.rsc) · [SHA-256](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/prepare-components-08.rsc.sha256) · [Step-by-step upgrade and recovery](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Upgrade)

### Replace the entire image

Choose this option **before** installing components if you need the image, marker and RouterOS scripts updated too. The [migration ZIP](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/uvpnc-upgrade-0.77b-to-0.8b.zip) verifies the original 0.77b binaries and rejects an already modified installation. It requires Python 3.10+, SSH and SFTP. Check the [ZIP checksum](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/uvpnc-upgrade-0.77b-to-0.8b.zip.sha256) and follow the [full migration instructions](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Upgrade#image).

> **Do not run the fresh installer for an upgrade.** Both upgrade methods were added after the initial release. Versions older than 0.77b and custom builds require a fresh installation.

### What's new in 0.8b

- [Personal scenarios](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Personal-scenarios) assign separate rules, routes and DNS to individual devices, subnets and ranges. Tasks run once per group. Shared service rules are skipped for that group.
- [Diagnostics](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Route-diagnostics) predicts routes from partial input and shows the actual matched rules and outbound chain for active connections. Open a rule or scenario directly from the results.
- [Clients](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Clients-and-DNS) can be added from DHCP leases. The upper Refresh button reconciles LAN networks and panel forwarding with RouterOS through the queue.
- [Core status](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Core-status) counts TCP and UDP traffic since startup, including closed connections. Subscription load balancers have separate links to their source profile and scenario.

### Choose an image

The four images use Alpine Linux 3.25.1 and Mihomo v1.19.35 with project patches for REALITY, BitTorrent, accounting and client DNS. UPX builds use UPX 5.3.1. No other VPN clients are bundled. A fresh installation starts on DIRECT with no subscriptions.

| RouterOS architecture | Standard download | UPX download |
|---|---:|---:|
| ARM32 (`arm`, ARMv7) | [28.09 MiB](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/universal-vpn-core-armv7.tar) | [19.36 MiB](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/universal-vpn-core-armv7-upx.tar) |
| ARM64 (`arm64`, 4 KiB pages) | [28.72 MiB](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/universal-vpn-core-arm64.tar) | [20.85 MiB](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/universal-vpn-core-arm64-upx.tar) |

These are download sizes. Leave extra space for extraction and data.

### Fresh installation from GitHub

[Check the router first](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Prepare-MikroTik). Use a new empty location. If replacing an older version, save backups and remove it using its own scripts. Do not mount the old data volume in a fresh installation.

Use RouterOS 7.25.x with the `container` package, `container=yes` and `fetch=yes`. Check the clock, DNS, GitHub access, trusted LAN and WAN lists, FakeIP network `198.18.0.0/16` and TCP ports 19091 and 8443. Keep your existing management connection if `www-ssl` is already in use.

Default VETH addresses are `172.31.41.2/24` and gateway `172.31.41.1`. [Choose a different subnet](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/VETH-network#install) before installation if needed. Run **one** of the commands below. The router architecture is detected automatically.

**Standard image.** A writable external ext4 disk is preferred. Allow 256 MiB free disk space on ARMv7 or 320 MiB on ARM64 before download.

```routeros
{ :global uvpn08Package "plain"; /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/v0.8b/scripts/install-latest.rsc" dst-path="uvpn-install-08.rsc" check-certificate=yes; /import file-name="uvpn-install-08.rsc" }
```

**UPX.** The loader checks internal storage first and stages the TAR on a temporary RAM disk. Before download allow 48 MiB disk and 96 MiB RAM for ARMv7 or 81 MiB disk and 192 MiB RAM for ARM64. Allow additional working memory for your subscriptions and rules.

```routeros
{ :global uvpn08Package "upx"; /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/v0.8b/scripts/install-latest.rsc" dst-path="uvpn-install-08.rsc" check-certificate=yes; /import file-name="uvpn-install-08.rsc" }
```

Wait for the success message, then open the LAN address printed by the installer, for example `http://192.168.88.1:19091/`. Follow [Quick setup](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Quick-setup) to add a subscription or server, choose a route and scenario, and check DNS and clients.

### Verification and downloads

The project tested component installation and rollback on all four 0.77b variants in QEMU. The physical hAP ax³ test on RouterOS 7.25.1 covered temporary download and extraction. Full ZIP migration on ARM64 USB storage was tested on that router, including a controlled failure and rollback.

[Manual installation](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Manual-installation) · [Recovery and removal](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Recovery-and-removal) · [Checksums](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/SHA256SUMS) · [Build metadata](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/BUILD-INFO.json) · [Mihomo source](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/mihomo-v1.19.35-uvpnc-source.tar.gz) · [Build notes in Russian](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.8b/experiments/ax3-lab/BUILD-0.8b.md)

[Back to English](#english) · [Вернуться к русской версии](#русский)
