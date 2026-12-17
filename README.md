# Universal VPN Core

Контейнер VPN для MikroTik RouterOS на ARMv7 и ARM64. [Текущий выпуск 0.77b](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.77b).

> [!CAUTION]
> **0.77b требует чистой установки. Обновление поверх 0.76b и более ранних версий не поддерживается.**
>
> Сохраните резервные копии RouterOS и панели на компьютере. Для переноса настроек между томами выберите в панели переносимую копию с паролем и включите в неё файлы MRS, если они нужны. Храните пароль отдельно. Удалите прежнюю установку её собственным скриптом и подготовьте пустой каталог. Не подключайте к новому образу старый том `/etc/mihomo`.

В 0.77b изменился порядок настройки сети контейнера. Установщик согласует адрес VETH и шлюз с правилами маршрутизации, доступом к REST и сертификатом RouterOS. Он также устанавливает обработчик смены адреса. Обычная замена панели оставит на роутере старые служебные объекты. Скрипты сверяют маркер установки и идентификатор образа своей версии.

[Установка и удаление 0.77b](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.77b/version/0.77b/universal-vpn/README.md) · [Инструкция для 0.76b](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.77b/version/0.76b/universal-vpn/README.md) · [Инструкция для 0.75b](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.77b/version/0.75b/universal-vpn/README.md)

## Что изменилось

- **Сеть контейнера.** Адрес VETH и шлюз можно задать при установке и изменить в «Состоянии ядра». При конфликте установщик предложит другой ввод. Если планировщик RouterOS отключён, смена сети подтверждается в терминале.
- **Маршрутизация.** Ответы по проброшенным портам исключены из перехвата VPN. В сценарии «Всё что заблокировано» панель учитывает порядок фильтров DNS, составные условия, активные IPv4-маршруты Telegram и обратный путь.
- **VPN.** При обновлении подписки панель сохраняет связь правил с узлами на общем адресе. Исправлен отбор независимых профилей и резервных серверов. Медленные проверки одной подписки больше не задерживают остальные бесконечно.
- **Ресурсы.** На главной показана память процессов по PSS. В «Состоянии ядра» можно задать мягкий и жёсткий лимиты ОЗУ. Ноль снимает соответствующий лимит. Изменение может перезапустить контейнер и прервать соединения.
- **Редакторы.** Исправлены повторное переключение сценариев, сохранение DNS и маршрутов после смены вкладки, работа с вложенными условиями «ИЛИ» и защита от перезаписи более свежих настроек.

[Полный список изменений](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.77b/version/0.77b/universal-vpn/CHANGELOG.md)

## Выбор образа

В комплект входят четыре образа для ARM32 и ARM64, обычные и сжатые UPX 5.3.1. Базовая система — Alpine Linux 3.25.1. Внутри один Mihomo v1.19.35 с патчами REALITY, BitTorrent, учёта трафика и DNS. Дополнительные VPN-клиенты в образ не включены. После чистой установки активен DIRECT, список подписок пуст.

| Архитектура RouterOS | Обычный TAR | TAR с UPX |
|---|---:|---:|
| ARM32 (`arm`, ARMv7) | [27,94 МиБ](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.77b/universal-vpn-core-armv7.tar) | [19,27 МиБ](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.77b/universal-vpn-core-armv7-upx.tar) |
| ARM64 (`arm64`, страницы 4 КиБ) | [28,58 МиБ](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.77b/universal-vpn-core-arm64.tar) | [20,76 МиБ](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.77b/universal-vpn-core-arm64-upx.tar) |

В таблице указан размер скачиваемого файла. При установке дополнительно нужно место для распаковки и данных.

## Установка из GitHub

На RouterOS 7.25.x проверьте пакет `container`, режим устройства (`container=yes`, `fetch=yes`), время, DNS и доступ к GitHub. Проверьте списки интерфейсов LAN и WAN, доступность сети FakeIP `198.18.0.0/16` и портов 8443 и 19091. Работайте из доверенной LAN. Если `www-ssl` уже настроена, сначала прочитайте [требования к роутеру](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.77b/version/0.77b/universal-vpn/README.md).

По умолчанию контейнер получает `172.31.41.2/24`, шлюз — `172.31.41.1`. При необходимости [задайте свою сеть VETH](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.77b/version/0.77b/universal-vpn/README.md#выбор-сети-veth) до запуска. Выполните **одну** команду в терминале MikroTik. Архитектура определяется автоматически.

**Обычный образ** предпочтителен для внешнего диска ext4. Перед загрузкой нужно 256 МиБ места для ARM32 или 320 МиБ для ARM64.

```routeros
{ :global uvpn077Package "plain"; /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/v0.77b/scripts/install-latest.rsc" dst-path="uvpn-install-077.rsc" check-certificate=yes; /import file-name="uvpn-install-077.rsc" }
```

**UPX** сначала проверяет внутренний накопитель и загружает TAR на временный диск в ОЗУ. Перед загрузкой для ARM32 нужно 48 МиБ места и 96 МиБ свободной ОЗУ, для ARM64 — 81 МиБ места и 192 МиБ ОЗУ. Для работы VPN с подписками и правилами оставьте дополнительную память.

```routeros
{ :global uvpn077Package "upx"; /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/v0.77b/scripts/install-latest.rsc" dst-path="uvpn-install-077.rsc" check-certificate=yes; /import file-name="uvpn-install-077.rsc" }
```

Дождитесь сообщения об успешной установке. С устройства в LAN откройте указанный в терминале адрес панели, например `http://192.168.88.1:19091/`. В «Быстрой настройке» добавьте подписку или соединение, выберите основной маршрут, сценарий, DNS и клиентов.

## Проверка выпуска

Все четыре образа запустились в QEMU с 256 и 512 МиБ ОЗУ. Проверены один процесс Mihomo, DIRECT, TUN, счётчики и управление лимитами памяти. Смену VETH проверяли с имитатором RouterOS REST. На физическом hAP ax³ проверены синтаксис пяти скриптов и сверка метаданных установщиком. Полную установку 0.77b с нуля на физическом роутере не проводили.

## Документация и файлы

[Ручная установка и удаление](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.77b/version/0.77b/universal-vpn/README.md) · [Контрольные суммы](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.77b/SHA256SUMS) · [Сведения о сборках](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.77b/BUILD-INFO.json) · [Исходники Mihomo](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.77b/mihomo-v1.19.35-uvpnc-source.tar.gz) · [Сборка из исходников](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.77b/experiments/ax3-lab/BUILD-0.77b.md)
