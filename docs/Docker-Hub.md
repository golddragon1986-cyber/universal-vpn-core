# Universal VPN Core for MikroTik

**[Fresh installation](https://github.com/golddragon1986-cyber/universal-vpn-core#install)** · [Upgrade](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Upgrade#path) · [First sign-in](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Panel-access#first) · [Русский](#русский)

Choose which sites and devices use a VPN from a local web panel on MikroTik. UvpnC includes Mihomo, client traffic statistics and DNS rules. You can give a device access to just its own traffic totals.

### Install on RouterOS

1. Back up RouterOS and stay connected from your LAN. [Check the Container package, permissions and free space](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation#preflight).
2. **Check permissions** with `/system/device-mode/print`. Skip this step if `container`, `fetch` and `scheduler` are already enabled. Otherwise, we recommend enabling them together before installation.

   ```routeros
   /system/device-mode/update container=yes fetch=yes scheduler=yes
   ```

   Follow the terminal prompt to confirm on the device. A software **Reboot** cancels the change. Check again after the router restarts. Without `scheduler`, each change to container names or addresses also requires confirmation in the terminal.

3. Run the [Docker Hub installer](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation#command) in WinBox. Choose **Full** for lower RAM use or **UPX** for less disk space. Confirm the drive and review the suggested names and VETH settings. The router downloads the setup scripts from GitHub and the image from Docker Hub.
4. Open **Panel from LAN**, create an administrator and [connect a server](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Quick-setup#vpn).

> New installations use **Fail-open** for IPv4. If the container fails, traffic may go directly through your ISP. [Review emergency mode](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Core-status#guard).

### Images and updates

**Docker Hub for image updates.** On successful installation, UvpnC sets the global RouterOS registry URL to `https://registry-1.docker.io` only if the URL, username and password are all empty. The approved RouterOS component upgrade uses the same check. Existing registry settings and hidden credentials are left untouched.

**Already installed?** Update the panel in **Components**. Open **Core settings → Container settings → Update RouterOS components**. The panel prepares and checks the files. With standard permissions, approve the change with one command in WinBox. The command stays available until executed. [Supported source versions](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.971b/version/0.971b/universal-vpn/README.md#profile). GitHub downloads the complete TAR for panel updates. Docker Hub can reuse both cached lower layers on image updates.

The [Python builder](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.971b/experiments/ax3-lab/build_release_092.py) produces [three OCI layers](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.971b/experiments/ax3-lab/oci_layers.py) for Alpine, Mihomo and the panel. The common tags select the platform automatically. The MikroTik installer uses the architecture tags to check the exact image ID before starting the container.

| Platform | Full | UPX |
|---|---|---|
| Automatic selection | `latest` · `0.971b` | `upx` · `0.971b-upx` |
| ARMv7 | `0.971b-armv7` | `0.971b-armv7-upx` |
| ARM64 | `0.971b-arm64` | `0.971b-arm64-upx` |
| x86 · experimental | `0.971b-386` | `0.971b-386-upx` |
| x86-64 · experimental | `0.971b-amd64` | `0.971b-amd64-upx` |

[Release notes, checksums and Mihomo source](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.971b)

---

## Русский

**[Чистая установка](https://github.com/golddragon1986-cyber/universal-vpn-core#установка)** · [Обновление](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Обновление#path) · [Первый вход](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Доступ-к-панели#first)

Выберите в веб-панели MikroTik, каким сайтам и устройствам нужен VPN. В UvpnC уже есть Mihomo, статистика трафика по клиентам и правила DNS. Устройству можно разрешить просмотр только собственной статистики.

### Установка на RouterOS

1. Сохраните резервную копию RouterOS и подключитесь из локальной сети. [Проверьте пакет Container, разрешения и свободное место](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Установка#preflight).
2. **Проверьте разрешения** командой `/system/device-mode/print`. Если `container`, `fetch` и `scheduler` уже включены, пропустите этот шаг. Иначе рекомендуем включить их вместе до установки.

   ```routeros
   /system/device-mode/update container=yes fetch=yes scheduler=yes
   ```

   Подтвердите изменение на самом устройстве по подсказке в терминале. Обычная команда **Reboot** отменит изменение. После перезагрузки повторите проверку. Без `scheduler` каждую смену имён или адресов контейнера придётся подтверждать ещё и в терминале.

3. Запустите [установщик Docker Hub](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Установка#command) в WinBox. Выберите **Full** для экономии ОЗУ или **UPX** для экономии места на диске. Подтвердите выбор диска, проверьте предложенные имена и параметры VETH. Роутер скачает скрипты с GitHub и образ с Docker Hub.
4. Откройте адрес из строки **Panel from LAN**, создайте администратора и [подключите сервер](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Быстрая-настройка#vpn).

> При чистой установке для IPv4 включается **Fail-open**. Если контейнер перестанет работать, трафик может пойти напрямую через провайдера. [Выберите аварийный режим](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Состояние-ядра#guard).

### Образы и обновление

**Docker Hub для обновлений образа.** После успешной установки UvpnC указывает в общих настройках RouterOS адрес `https://registry-1.docker.io`, только если адрес реестра, логин и пароль пусты. При подтверждённом обновлении компонентов RouterOS действует та же проверка. Если реестр уже задан или учётные данные скрыты, настройки сохраняются.

**Контейнер уже установлен?** Обновите панель в «Компонентах». Откройте **Настройки ядра → Настройки контейнера → Обновить компоненты RouterOS**. Панель подготовит и проверит файлы. При штатных правах подтвердите операцию одной командой в WinBox. Команда доступна до выполнения. [Поддерживаемые исходные версии](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.971b/version/0.971b/universal-vpn/README.md#профиль). Для обновления панели GitHub отдаёт весь TAR. При замене образа Docker Hub может повторно использовать сохранённые слои базы и ядра.

[Сборщик на Python](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.971b/experiments/ax3-lab/build_release_092.py) формирует [три слоя OCI](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.971b/experiments/ax3-lab/oci_layers.py) для Alpine, Mihomo и панели. Общие теги выбирают платформу автоматически. Установщик MikroTik использует теги архитектур, чтобы проверить точный ID образа перед запуском контейнера.

| Платформа | Full | UPX |
|---|---|---|
| Автовыбор | `latest` · `0.971b` | `upx` · `0.971b-upx` |
| ARMv7 | `0.971b-armv7` | `0.971b-armv7-upx` |
| ARM64 | `0.971b-arm64` | `0.971b-arm64-upx` |
| x86 · экспериментальная | `0.971b-386` | `0.971b-386-upx` |
| x86-64 · экспериментальная | `0.971b-amd64` | `0.971b-amd64-upx` |

[Изменения, контрольные суммы и исходники Mihomo](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.971b)
