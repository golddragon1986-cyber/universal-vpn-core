# Universal VPN Core

Контейнер VPN для MikroTik RouterOS на ARMv7 и ARM64. [Текущий выпуск 0.76b](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.76b).

> [!CAUTION]
> **Только чистая установка. Обновление поверх предыдущих версий, включая 0.75b, не поддерживается.**
>
> Сохраните на компьютере резервные копии RouterOS и панели, адреса подписок, сценарии и правила. Для удаления используйте скрипт установленной версии. Подготовьте пустой каталог. Старый том `/etc/mihomo` подключать к новой установке нельзя.

В 0.76b изменились базовая система Alpine, исполняемые файлы и комплект установочных скриптов. Обновление панели или отдельного компонента не заменяет весь образ. Скрипты сверяют идентификатор образа и метку своей версии, чтобы защитить существующую установку. Для 0.75b сохранена [отдельная инструкция](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.76b/version/0.75b/universal-vpn/README.md).

## Что изменилось

- Alpine Linux 3.25.1, Rust 1.100.1, Go 1.27.5. Из системной части убраны 13 пакетов, включая остаточные зависимости Python, tcpdump и ethtool.
- Один Mihomo v1.19.35 с патчами REALITY, BitTorrent, учёта трафика и DNS. Дополнительные VPN-клиенты не входят в образы. При первом запуске выбран DIRECT, подписок и соединений нет.
- В ARM64 уменьшено выравнивание файлов всех 115 модулей xtables. Сохранены APK, сертификаты, iptables и nftables. Для сжатых образов применён UPX 5.3.1 с LZMA.
- Загрузчик получает все четыре скрипта и выбранный TAR из одного выпуска. Для UPX архив временно размещается в ОЗУ. Образ и настройки остаются на постоянном накопителе.

В тесте сборки-кандидата с пустой конфигурацией после запуска на ext4 у ARM64 занято около 78 МиБ вместо 92 МиБ в 0.75b. С UPX получилось около 32 МиБ вместо 51 МиБ. Для ARM32 соответствующие значения составили около 73 и 27 МиБ. Это измерения в QEMU. Оставляйте место для распаковки, кеша и пользовательских данных.

## Выбор образа

| Архитектура RouterOS | Обычный TAR | TAR с UPX |
|---|---|---|
| `arm` · ARM32, ARMv7 | [armv7.tar](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.76b/universal-vpn-core-armv7.tar) · 27,88 МиБ | [armv7-upx.tar](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.76b/universal-vpn-core-armv7-upx.tar) · 19,23 МиБ |
| `arm64` · ARM64 | [arm64.tar](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.76b/universal-vpn-core-arm64.tar) · 28,54 МиБ | [arm64-upx.tar](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.76b/universal-vpn-core-arm64-upx.tar) · 20,73 МиБ |

Указан объём загрузки. Установщику требуется дополнительное место для распаковки.

**Оба образа ARM64 рассчитаны на ядро со страницами 4 КиБ.** Для устройств со страницами 16 или 64 КиБ эти сборки не подходят. Если места хватает, выбирайте обычный образ. UPX экономит место на накопителе и требует больше оперативной памяти при работе.

## Установка из GitHub

Для установки нужны RouterOS 7.25.x с пакетом `container`, разрешения `container` и `fetch` в device mode, доверенная сеть `LAN` и настроенный `WAN`. Перед установкой проверьте [ограничения и сетевые параметры](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.76b/version/0.76b/universal-vpn/README.md). Автоматическая установка меняет настройки RouterOS и включает перенаправление трафика после проверки готовности.

Выполните **одну** команду в терминале MikroTik. Архитектуру загрузчик определит сам.

**Обычный образ.** Приоритет у внешнего диска ext4. Перед загрузкой нужно 256 МиБ свободного места для ARM32 или 320 МиБ для ARM64.

```routeros
{ :global uvpn076Package "plain"; /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/8f15b6204bf3fbabe8b7d1b86135691f79d34ab1/scripts/install-latest.rsc" dst-path="uvpn-install-076.rsc" check-certificate=yes; /import file-name="uvpn-install-076.rsc" }
```

**UPX.** Приоритет у внутреннего накопителя. Перед загрузкой нужно 192 МиБ свободной ОЗУ и 65 МиБ на диске для ARM32 или 81 МиБ для ARM64. Временный диск `uvpn076ram` создаётся автоматически.

```routeros
{ :global uvpn076Package "upx"; /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/8f15b6204bf3fbabe8b7d1b86135691f79d34ab1/scripts/install-latest.rsc" dst-path="uvpn-install-076.rsc" check-certificate=yes; /import file-name="uvpn-install-076.rsc" }
```

Дождитесь сообщения об успешной установке. Откройте показанный в терминале адрес панели с устройства в LAN, например `http://192.168.88.1:19091/`. В «Быстрой настройке» добавьте подписку или соединение, выберите основной маршрут, сценарий, DNS и клиентов.

## Документация и файлы

[Установка и удаление](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.76b/version/0.76b/universal-vpn/README.md) · [Контрольные суммы](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.76b/SHA256SUMS) · [Сведения о сборках](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.76b/BUILD-INFO.json) · [Исходники Mihomo](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.76b/mihomo-v1.19.35-uvpnc-source.tar.gz) · [Сборка из исходников](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.76b/experiments/ax3-lab/BUILD-0.76b.md)

Все четыре финальных образа прошли запуск в QEMU с 256 МиБ ОЗУ. Проверены версия панели, один процесс Mihomo, интерфейс TUN, маршрут по умолчанию в таблице 206 и API учёта трафика. Установочные скрипты прошли статическую проверку. Полный цикл установки 0.76b на физическом RouterOS не проверялся.
