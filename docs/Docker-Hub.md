# Universal VPN Core for MikroTik

**[Fresh installation](https://github.com/golddragon1986-cyber/universal-vpn-core#install)** · [Upgrade](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Upgrade#path) · [First sign-in](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Panel-access#first) · [Русский](#русский)

Choose which sites and devices use a VPN from a local web panel on MikroTik. UvpnC includes Mihomo, client traffic statistics and DNS rules. You can give a device access to just its own traffic totals.

**Learn by example** · [Test a draft](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Quick-setup#test) · [Import a scenario](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Built-in-scenarios#json) · [Read the traffic chart](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Traffic-chart#sample) · [Compare image downloads](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Full-image-update#layers)

### Install on RouterOS

1. Back up RouterOS and stay connected from your LAN. [Check the Container package, permissions and free space](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation#preflight).
2. **Check permissions** with `/system/device-mode/print`. Skip this step if `container`, `fetch` and `scheduler` are already enabled. Otherwise, we recommend enabling them together before installation.

   ```routeros
   /system/device-mode/update container=yes fetch=yes scheduler=yes
   ```

   Follow the terminal prompt to confirm on the device. A software **Reboot** cancels the change. Check again after the router restarts. Without `scheduler`, each change to container names or addresses also requires confirmation in the terminal.

3. Run the [Docker Hub installer](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation#command) in WinBox. Check the seven names, choose **Full** for lower RAM use or **UPX** for less disk space, then confirm the drive and VETH settings. The router downloads the setup scripts from GitHub and the image from Docker Hub.
4. Open **Panel from LAN**, create an administrator and [connect a server](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Quick-setup#vpn).

> New installations use **Fail-open** for IPv4. If the container fails, traffic may go directly through your ISP. [Review emergency mode](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Core-status#guard).

### Images and updates

**Docker Hub for image updates.** On successful installation, UvpnC sets the global RouterOS registry URL to `https://registry-1.docker.io` only if the URL, username and password are all empty. The approved RouterOS component upgrade uses the same check. Existing registry settings and hidden credentials are left untouched.

**Upgrading from 0.971b?** Update the panel in **Components** for the new features. Update the image or installed Alpine packages separately for the system updates. Docker Hub can reuse the cached Mihomo layer and download just the new base and panel. [Download sizes and upgrade steps](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.98b/version/0.98b/universal-vpn/README.md#upgrade).

**ARM64 Full.** With the matching Mihomo layer cached, the router downloads **10.16 MiB** of new layers instead of **28.85 MiB**. A panel-only update from GitHub downloads the **28.87 MiB** TAR. [Review Alpine packages](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Upgrade#alpine).

The [Python builder](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.98b/experiments/ax3-lab/build_release_092.py) produces [three OCI layers](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.98b/experiments/ax3-lab/oci_layers.py) for Alpine, Mihomo and the panel. The common tags select the platform automatically. The MikroTik installer uses the architecture tags to check the exact image ID before starting the container.

| Platform | Full | UPX |
|---|---|---|
| Automatic selection | `latest` · `0.98b` | `upx` · `0.98b-upx` |
| ARMv7 | `0.98b-armv7` | `0.98b-armv7-upx` |
| ARM64 | `0.98b-arm64` | `0.98b-arm64-upx` |
| x86 · experimental | `0.98b-386` | `0.98b-386-upx` |
| x86-64 · experimental | `0.98b-amd64` | `0.98b-amd64-upx` |

[Release notes, checksums and Mihomo source](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.98b)

---

## Русский

**[Чистая установка](https://github.com/golddragon1986-cyber/universal-vpn-core#установка)** · [Обновление](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Обновление#path) · [Первый вход](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Доступ-к-панели#first)

Выберите в веб-панели MikroTik, каким сайтам и устройствам нужен VPN. В UvpnC уже есть Mihomo, статистика трафика по клиентам и правила DNS. Устройству можно разрешить просмотр только собственной статистики.

**Примеры настройки** · [Проверить черновик](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Быстрая-настройка#test) · [Импортировать сценарий](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Сценарии#json) · [Разобрать график трафика](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/График-трафика#sample) · [Сравнить объёмы загрузки](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Обновление-образа#layers)

### Установка на RouterOS

1. Сохраните резервную копию RouterOS и подключитесь из локальной сети. [Проверьте пакет Container, разрешения и свободное место](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Установка#preflight).
2. **Проверьте разрешения** командой `/system/device-mode/print`. Если `container`, `fetch` и `scheduler` уже включены, пропустите этот шаг. Иначе рекомендуем включить их вместе до установки.

   ```routeros
   /system/device-mode/update container=yes fetch=yes scheduler=yes
   ```

   Подтвердите изменение на самом устройстве по подсказке в терминале. Обычная команда **Reboot** отменит изменение. После перезагрузки повторите проверку. Без `scheduler` каждую смену имён или адресов контейнера придётся подтверждать ещё и в терминале.

3. Запустите [установщик Docker Hub](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Установка#command) в WinBox. Проверьте семь имён и выберите **Full** для экономии ОЗУ или **UPX** для экономии места на диске. Затем подтвердите диск и параметры VETH. Роутер скачает скрипты с GitHub и образ с Docker Hub.
4. Откройте адрес из строки **Panel from LAN**, создайте администратора и [подключите сервер](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Быстрая-настройка#vpn).

> При чистой установке для IPv4 включается **Fail-open**. Если контейнер перестанет работать, трафик может пойти напрямую через провайдера. [Выберите аварийный режим](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Состояние-ядра#guard).

### Образы и обновление

**Docker Hub для обновлений образа.** После успешной установки UvpnC указывает в общих настройках RouterOS адрес `https://registry-1.docker.io`, только если адрес реестра, логин и пароль пусты. При подтверждённом обновлении компонентов RouterOS действует та же проверка. Если реестр уже задан или учётные данные скрыты, настройки сохраняются.

**При переходе с 0.971b** обновите панель в «Компонентах» для получения новых функций. Отдельно обновите образ или установленные пакеты Alpine. Если слой Mihomo сохранился в кеше, Docker Hub загрузит только новую базу и панель. [Объём загрузки и порядок обновления](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.98b/version/0.98b/universal-vpn/README.md#обновление).

**ARM64 Full.** Если слой Mihomo сохранился, роутер скачает **10,16 МиБ** новых слоёв вместо **28,85 МиБ**. Для обновления одной панели с GitHub загрузится TAR размером **28,87 МиБ**. [Какие пакеты Alpine обновить](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Обновление#alpine).

[Сборщик на Python](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.98b/experiments/ax3-lab/build_release_092.py) формирует [три слоя OCI](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.98b/experiments/ax3-lab/oci_layers.py) для Alpine, Mihomo и панели. Общие теги выбирают платформу автоматически. Установщик MikroTik использует теги архитектур, чтобы проверить точный ID образа перед запуском контейнера.

| Платформа | Full | UPX |
|---|---|---|
| Автовыбор | `latest` · `0.98b` | `upx` · `0.98b-upx` |
| ARMv7 | `0.98b-armv7` | `0.98b-armv7-upx` |
| ARM64 | `0.98b-arm64` | `0.98b-arm64-upx` |
| x86 · экспериментальная | `0.98b-386` | `0.98b-386-upx` |
| x86-64 · экспериментальная | `0.98b-amd64` | `0.98b-amd64-upx` |

[Изменения, контрольные суммы и исходники Mihomo](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.98b)
