# Universal VPN Core

Контейнер VPN для MikroTik RouterOS на ARMv7 и ARM64. [Текущий выпуск 0.8b](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.8b).

## Переход с 0.77b

Для обновления штатной 0.77b используйте [отдельную утилиту перехода на 0.8b](scripts/upgrade08/README.md). Она запускается на компьютере администратора, проверяет оба образа, сохраняет настройки и накопительную статистику и автоматически возвращает прежнюю версию при ошибке. Во время замены соединения прервутся.

> [!CAUTION]
> **Команды установки из GitHub ниже предназначены только для чистой установки.** Если обновляете 0.77b, не удаляйте контейнер и том данных. Для более ранних версий переход на месте не поддерживается.

Персональные сценарии, раздельный DNS и запись пути соединений требуют согласованных версий панели и Mihomo. При замене одной панели старое ядро не сможет выполнить эти функции. Скрипты RouterOS проверяют маркер установки и идентификатор образа своей версии.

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

## Установка из GitHub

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

## Проверка выпуска

Образы проверены в изолированных виртуальных машинах ARMv7 и ARM64. Синтаксис скриптов проверен на RouterOS без импорта. Полная установка 0.8b с нуля на физическом роутере не проводилась.

## Документация и файлы

[Ручная установка и удаление](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.8b/version/0.8b/universal-vpn/README.md) · [Контрольные суммы](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/SHA256SUMS) · [Сведения о сборках](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/BUILD-INFO.json) · [Исходники Mihomo](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/mihomo-v1.19.35-uvpnc-source.tar.gz) · [Сборка из исходников](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.8b/experiments/ax3-lab/BUILD-0.8b.md)
