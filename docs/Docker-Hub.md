# Universal VPN Core for MikroTik

**[Fresh installation](https://github.com/golddragon1986-cyber/universal-vpn-core#install)** · [Upgrade](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Upgrade#path) · [First sign-in](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Panel-access#first) · [Русский](#русский)

Choose which sites and devices use a VPN from a local web panel on MikroTik. UvpnC includes Mihomo, client traffic statistics and DNS rules. You can give a device access to just its own traffic totals.

### Install on RouterOS

1. Back up RouterOS and stay connected from your LAN. [Check the Container package, permissions and free space](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation#preflight).
2. Run the [Docker Hub installer](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation#command) in WinBox. Choose **Full** for lower RAM use or **UPX** for less disk space. Confirm the drive. The router downloads the setup scripts from GitHub and the image from Docker Hub.
3. Open **Panel from LAN**, create an administrator and [connect a server](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Quick-setup#vpn).

> New installations use **Fail-open** for IPv4. If the container fails, traffic may go directly through your ISP. [Review emergency mode](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Core-status#guard).

### Images and updates

**Upgrading from 0.96b?** Update the panel in **Components** and refresh the page. You can keep the existing image and Mihomo. A panel update from GitHub downloads the TAR. For a [full image update](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Full-image-update), Docker Hub can reuse the cached system and Mihomo layers and download only the new panel layer.

| Platform | Full | UPX |
|---|---|---|
| Automatic selection | `latest` · `0.97b` | `upx` · `0.97b-upx` |
| ARMv7 | `0.97b-armv7` | `0.97b-armv7-upx` |
| ARM64 | `0.97b-arm64` | `0.97b-arm64-upx` |
| x86 · experimental | `0.97b-386` | `0.97b-386-upx` |
| x86-64 · experimental | `0.97b-amd64` | `0.97b-amd64-upx` |

[Release notes, checksums and Mihomo source](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.97b)

---

## Русский

**[Чистая установка](https://github.com/golddragon1986-cyber/universal-vpn-core#установка)** · [Обновление](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Обновление#path) · [Первый вход](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Доступ-к-панели#first)

Выберите в веб-панели MikroTik, каким сайтам и устройствам нужен VPN. В UvpnC уже есть Mihomo, статистика трафика по клиентам и правила DNS. Устройству можно разрешить просмотр только собственной статистики.

### Установка на RouterOS

1. Сохраните резервную копию RouterOS и подключитесь из локальной сети. [Проверьте пакет Container, разрешения и свободное место](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Установка#preflight).
2. Запустите [установщик Docker Hub](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Установка#command) в WinBox. Выберите **Full** для экономии ОЗУ или **UPX** для экономии места на диске. Подтвердите выбор диска. Роутер скачает скрипты с GitHub и образ с Docker Hub.
3. Откройте адрес из строки **Panel from LAN**, создайте администратора и [подключите сервер](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Быстрая-настройка#vpn).

> При чистой установке для IPv4 включается **Fail-open**. Если контейнер перестанет работать, трафик может пойти напрямую через провайдера. [Выберите аварийный режим](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Состояние-ядра#guard).

### Образы и обновление

**При переходе с 0.96b** достаточно обновить панель в «Компонентах» и перезагрузить страницу. Образ и Mihomo можно оставить прежними. Для обновления панели с GitHub скачивается архив TAR. При [замене образа](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Обновление-образа) через Docker Hub роутер с сохранёнными слоями системы и Mihomo скачает только новый слой панели.

| Платформа | Full | UPX |
|---|---|---|
| Автовыбор | `latest` · `0.97b` | `upx` · `0.97b-upx` |
| ARMv7 | `0.97b-armv7` | `0.97b-armv7-upx` |
| ARM64 | `0.97b-arm64` | `0.97b-arm64-upx` |
| x86 · экспериментальная | `0.97b-386` | `0.97b-386-upx` |
| x86-64 · экспериментальная | `0.97b-amd64` | `0.97b-amd64-upx` |

[Изменения, контрольные суммы и исходники Mihomo](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.97b)
