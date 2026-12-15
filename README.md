# Universal VPN Core

Контейнер VPN для MikroTik RouterOS на ARMv7 и ARM64. [Текущий выпуск 0.75b](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.75b)

> [!CAUTION]
> **С более ранних версий обновиться до 0.75b нельзя. Нужна чистая установка.**
>
> Сохраните на компьютере резервные копии RouterOS и панели, адреса подписок и свои правила. Удалите прежнюю установку скриптом **её версии**. При установке 0.75b используйте новый пустой каталог данных. Не подключайте к нему старый том `/etc/mihomo`.

Прежняя панель обновлялась архивом Python `panel.tar.gz`. В 0.75b панель и служба запуска собраны на Rust и входят в образ. Изменились запуск Mihomo, формат рабочего состояния и управление маршрутами RouterOS. Старый обновлятор не заменяет эти части контейнера. Перенос старого каталога целиком может привести к расхождению настроек панели и правил на роутере.

**Что можно перенести.** После чистой установки в разделе «Резервная копия» можно импортировать из копии Python-панели 0.7.3 формата 2 новые HTTPS-подписки и обычные соединения Mihomo. Соединения останутся выключенными, автоматизация подписок не запустится. Профили, сценарии, правила, DNS, задачи и скрипты настройте заново.

## Что изменилось

- Панель на Rust с мастером настройки, очередью операций и потоковыми графиками скорости и нагрузки.
- Один экземпляр Mihomo v1.19.35 с патчами REALITY, BitTorrent, учёта трафика и DNS. Дополнительные VPN-клиенты в образ не входят.
- Сценарии с RealIP при необходимости автоматически создают отдельную таблицу RouterOS с маршрутом через контейнер. Явные политики клиентов имеют приоритет. Для выборочного FakeIP предусмотрен маршрут `198.18.0.0/16`.
- Все четыре образа поставляются без пользовательских данных, подписок и готовых VPN-подключений.

## Выбор образа

| RouterOS | Без сжатия | Сжатие UPX |
|---|---|---|
| `arm` · ARM32, ARMv7 | [armv7.tar](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.75b/universal-vpn-core-armv7.tar) · 30,77 МиБ | [armv7-upx.tar](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.75b/universal-vpn-core-armv7-upx.tar) · 26,15 МиБ |
| `arm64` · ARM64 | [arm64.tar](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.75b/universal-vpn-core-arm64.tar) · 31,84 МиБ | [arm64-upx.tar](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.75b/universal-vpn-core-arm64-upx.tar) · 28,03 МиБ |

Указан размер TAR для скачивания. При достаточном месте выбирайте обычный образ. UPX уменьшает размер установленных файлов панели и Mihomo, но при запуске им может потребоваться больше ОЗУ.

## Установка из GitHub

Понадобятся RouterOS с пакетом `container`, разрешения `container` и `fetch`, настроенные списки интерфейсов `LAN` и `WAN`. Перед запуском проверьте [место на диске, сетевые параметры и порядок удаления](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/f7cac8ea134e858c29058912294e462a5daaf3bb/version/0.75b/universal-vpn/README.md).

Выполните **одну** из команд в терминале MikroTik. Загрузчик сам определит архитектуру.

**Обычный образ**

```routeros
{ :global uvpn075Package "plain"; /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/3972e66b534a2fc1df9e86b9b3619311f9e14a19/scripts/install-latest.rsc" dst-path="uvpn-install-075.rsc" check-certificate=yes; /import file-name="uvpn-install-075.rsc" }
```

**UPX для ARM32 и ARM64.** Архив скачивается на временный диск в ОЗУ. Для начала установки нужно 192 МиБ свободного ОЗУ и 65 МиБ на накопителе для ARM32 или 81 МиБ для ARM64. Загрузчик сначала выбирает внутреннюю память. Если места мало, он ищет один доступный для записи диск ext4. Образ и настройки остаются на выбранном накопителе. После распаковки загрузчик освобождает временный диск.

Для UPX используйте команду ниже. Старая команда с `/v0.75b/scripts/install-latest.rsc` и скрипты в разделе Assets относятся к первоначальному установщику. Четыре образа 0.75b остались прежними.

**Сжатый образ UPX**

```routeros
{ :global uvpn075Package "upx"; /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/3972e66b534a2fc1df9e86b9b3619311f9e14a19/scripts/install-latest.rsc" dst-path="uvpn-install-075.rsc" check-certificate=yes; /import file-name="uvpn-install-075.rsc" }
```

Дождитесь сообщения об успешном завершении. Откройте с доверенного устройства в LAN адрес из отчёта, например `http://192.168.88.1:19091/`. В мастере добавьте подписку или соединение, выберите основной маршрут и сценарий.

## Ручная установка и удаление

Для ручной установки UPX скачайте [исправленный 01-install.rsc](https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/5770a139655c7721173ad9fe83a235fdb09c68b0/version/0.75b/universal-vpn/01-install.rsc) и следуйте инструкции ниже. Его SHA-256 равен `7d04d4c240369156a3336cdf795a9c9b23319411de031f2183280f90dd377301`. Для обычного варианта берите все файлы из Assets. Образы и файлы из Assets сверяйте с [SHA256SUMS](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.75b/SHA256SUMS).

[Полная инструкция по установке и удалению](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/f7cac8ea134e858c29058912294e462a5daaf3bb/version/0.75b/universal-vpn/README.md) · [Исходники изменённого Mihomo](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.75b/mihomo-v1.19.35-uvpnc-source.tar.gz) · [Сведения о сборках](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.75b/BUILD-INFO.json)

[Сборка из исходников](experiments/ax3-lab/BUILD-0.75b.md) · [Инструкция для прежнего выпуска 0.72b](version/0.72b/universal-vpn/README.md)
