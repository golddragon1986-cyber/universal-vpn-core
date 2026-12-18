# Universal VPN Core

Контейнер VPN для MikroTik RouterOS на ARMv7 и ARM64. [Текущий выпуск 0.8b](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.8b).

## Обновление с 0.77b до 0.8b

**Если у вас штатная 0.77b, удалять контейнер и том данных не нужно.** Для ARMv7 и ARM64, включая UPX, доступен отдельный обновлятор. Он сохраняет подписки, настройки, правила, сценарии и накопительную статистику. При ошибке до завершения обновления утилита автоматически возвращает 0.77b.

**[Скачать обновлятор ZIP](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/uvpnc-upgrade-0.77b-to-0.8b.zip)** · [SHA-256 архива](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/uvpnc-upgrade-0.77b-to-0.8b.zip.sha256) · [Инструкция и восстановление](scripts/upgrade08/README.md)

1. Сохраните резервную копию RouterOS. Подключитесь из доверенной LAN независимо от обновляемого VPN. Понадобятся Python 3.10+, SSH и SFTP. Сверьте ключ SSH роутера и добавьте его в `known_hosts`.
2. Проверьте SHA-256, распакуйте ZIP и перейдите на компьютере в каталог с `upgrade.py`. Подставьте адрес роутера и имя администратора. Эти команды установят зависимости на компьютер и проверят готовность роутера без изменения его настроек.

```sh
python -m pip install -r requirements.txt
python upgrade.py --host 192.168.88.1 --user admin --ask-pass
```

3. Если проверка прошла, запустите обновление. Задайте пароль для шифрования журнала. Храните пароль отдельно от файла `before-08.uv08`.

```sh
python upgrade.py --host 192.168.88.1 --user admin --ask-pass --apply --backup before-08.uv08
```

Во время замены контейнера VPN-соединения прервутся. Сохраняются суммы «Учёта трафика». Графики в памяти и счётчики с момента запуска ядра начнутся заново. Не закрывайте терминал до окончания операции. Если компьютер выключился или связь долго недоступна, после восстановления доступа используйте `--recover` с тем же журналом и кэшем по инструкции.

> [!IMPORTANT]
> **Команды RouterOS ниже предназначены только для чистой установки.** Обновлятор добавлен после выхода 0.8b. Требование чистой установки в первоначальных README и CHANGELOG относится к исходному комплекту без обновлятора. Для версий до 0.77b и нестандартных сборок автоматический переход не поддерживается.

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

На hAP ax³ с RouterOS 7.25.1 и обычным образом ARM64 на USB проверены переход с 0.77b, автоматический откат при контрольной ошибке и повторное успешное обновление. Сохранились подписка, настройки и накопленные счётчики. Для четырёх вариантов ARMv7 и ARM64 с UPX и без него перенос данных и возврат проверены в QEMU.

## Документация и файлы

[Ручная установка и удаление](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.8b/version/0.8b/universal-vpn/README.md) · [Контрольные суммы исходного комплекта](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/SHA256SUMS) · [Сведения о сборках](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/BUILD-INFO.json) · [Исходники Mihomo](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.8b/mihomo-v1.19.35-uvpnc-source.tar.gz) · [Сборка из исходников](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.8b/experiments/ax3-lab/BUILD-0.8b.md)
