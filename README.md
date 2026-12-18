# Universal VPN Core

Контейнер VPN для MikroTik RouterOS на ARMv7 и ARM64. [Текущий выпуск 0.8b](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.8b).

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
