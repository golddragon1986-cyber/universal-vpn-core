# Universal VPN Core 0.93b · Fix 1

[English](#english) · [Русский](#русский) · [SHA-256](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.93b/uvpnc-0.93b-fix1-SHA256SUMS)

| RouterOS | Kit · Full + UPX |
|---|---|
| arm | [ARMv7](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.93b/uvpnc-0.93b-fix1-armv7.zip) |
| arm64 | [ARM64](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.93b/uvpnc-0.93b-fix1-arm64.zip) |
| x86 · experimental | [386](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.93b/uvpnc-0.93b-fix1-386.zip) |
| x86-64 · experimental | [amd64](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.93b/uvpnc-0.93b-fix1-amd64.zip) |

## English

This optional kit patches the panel and Mihomo on a running **stock 0.93b** container. The GitHub TARs, Docker Hub images, image ID, release tag and version stay unchanged. Installing the original release again replaces the fixes. A version check alone will not offer Fix 1.

- The connection monitor and rule editor share persistent rule IDs. Per-rule totals start when the patched core runs. Earlier totals by type remain available. No client–rule pairs are stored.
- Components adds version selection, compatibility and resource checks, recovery diagnostics and rollback. Image sources include GitHub and Docker Hub where supported.

### Installation

1. Back up UvpnC and RouterOS. Keep LAN access independent of the VPN. Finish other jobs and resolve drafts. Verify the ZIP against the Fix 1 checksum file and extract it **on your computer**. Select the directory matching the installed build, Full or UPX. Use only one variant. This procedure requires the original component hashes, the standard container and VETH names, and a writable data mount. Plan for **at least 96 MiB free RAM**. Allow about **200 MiB free disk for Full or 70 MiB for UPX** as a conservative working budget for transfer, staging and rollback when both volumes share a disk. Check both volumes separately if needed. Avoid power loss.
2. Run `/container/mounts/print detail`. Locate the source directory mounted at `/etc/mihomo` for the running container. Upload **only** `uvpnc-fix1-panel` into that directory. Upload `prepare-panel.rsc` to the root of Files. Leave existing files intact. Run `/import file-name=prepare-panel.rsc`.
3. Wait for **FIX1-READY panel**. If it is missing, stop even if RouterOS prints `done`. Open **Components → Panel → Prepared build → Install**, check the displayed hash prefix and confirm. Reload the page and verify **Fix 1**. The panel stages in RAM. If the router restarts before installation, check the prepared slot again.
4. Repeat for `uvpnc-fix1-mihomo` and `prepare-mihomo.rsc` using `/import file-name=prepare-mihomo.rsc`. Wait for **FIX1-READY mihomo** and install the prepared build in the **Mihomo** row. The core stages on disk. Active VPN connections will reconnect.
5. Verify the hashes in Components, active traffic and rule IDs in Diagnostics. Remove only your two transfer files and the two uploaded preparation scripts. Keep the data directory and rollback copies. To undo, check the previous digests against the stock values in `FIX1.json` and restore **Mihomo first, then the panel**. Rollback uses current settings. An existing panel rollback slot is preserved and may refer to a different build.

`readiness.rsc` is an optional RouterOS precheck. `versions.rsc` switches **stock images** and is **not part of this installation**. The local patch procedure does not require RouterOS Fetch.

## Русский

Дополнение для работающего **штатного контейнера 0.93b** обновляет панель и Mihomo. Исходные TAR на GitHub, образы Docker Hub, ID образа, тег и номер версии остаются прежними. Повторная установка оригинала заменит исправления. Поиск версий сам по себе Fix 1 не предложит.

- Монитор соединений, трассировка и редактор используют постоянные ID правил. Суммы по каждому правилу накапливаются с момента запуска нового ядра. Старая статистика по типам сохраняется. Пары «клиент — правило» не записываются.
- В «Компонентах» появились выбор версии, проверка совместимости и ресурсов, диагностика и откат. Источники образов зависят от выпуска и включают GitHub и Docker Hub.

### Установка

1. Сохраните резервные копии UvpnC и RouterOS. Обеспечьте доступ по LAN независимо от VPN. Завершите задания, примените или отмените черновики. Сверьте SHA-256 архива по списку Fix 1, распакуйте ZIP **на компьютере**. Выберите папку установленного варианта Full или UPX. Нужны исходные хеши компонентов, штатные имена контейнера и VETH, доступный на запись том данных. Проверьте наличие **96 МиБ свободной ОЗУ**. Если данные и контейнер на одном диске, для передачи файлов, подготовки и отката рекомендуем с запасом около **200 МиБ свободного места для Full или 70 МиБ для UPX**. Для разных дисков проверьте каждый отдельно. Не отключайте питание.
2. Выполните `/container/mounts/print detail`. Найдите каталог `src`, подключённый к `/etc/mihomo` работающего контейнера. Загрузите туда **только** `uvpnc-fix1-panel`, а в корень Files загрузите `prepare-panel.rsc`. Существующие файлы не перезаписывайте. Выполните `/import file-name=prepare-panel.rsc`.
3. Дождитесь **FIX1-READY panel**. Если этой строки нет, остановитесь, даже если RouterOS напечатал `done`. Откройте **Компоненты → Панель → Подготовленная сборка → Установить**, сверьте начало SHA-256 и подтвердите. Обновите страницу и проверьте отметку **Fix 1**. Панель готовится в ОЗУ. После перезагрузки до установки проверьте наличие подготовленной сборки повторно.
4. Повторите действия для `uvpnc-fix1-mihomo` и `prepare-mihomo.rsc`. Выполните `/import file-name=prepare-mihomo.rsc`. После **FIX1-READY mihomo** установите подготовленную сборку в строке **Mihomo**. Ядро готовится на диске. Активные VPN-соединения переподключатся.
5. Сверьте хеши компонентов, проверьте трафик и ID правил в «Диагностике». Удалите только два переданных файла и два загруженных скрипта подготовки. Сохраните каталог данных и резервные копии. Для отката сверьте хеши прошлых версий с исходными в `FIX1.json` и верните **сначала Mihomo, затем панель**. Откат использует текущие настройки. Если резервная копия панели уже существовала, она сохранится и может относиться к другой сборке.

`readiness.rsc` выполняет дополнительную проверку RouterOS. Меню `versions.rsc` переключает **исходные образы**. Для установки Fix 1 его запускать не нужно. Локальная подготовка работает и при отключённом Fetch.

[Правила и статистика](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/main/experiments/ax3-lab/RULE-IDS.md) · [Выбор версии](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/main/experiments/ax3-lab/VERSION-MANAGER.md) · [Восстановление](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/main/experiments/ax3-lab/UPDATE-RECOVERY.md)

[Panel source](https://github.com/golddragon1986-cyber/universal-vpn-core/tree/42e35cc41aa91595483921baefc18d3a97e0c672/experiments/ax3-lab/rust) · [Mihomo 1.19.36 source with Fix 1](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.93b/uvpnc-0.93b-fix1-source.zip) · [Release](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.93b)
