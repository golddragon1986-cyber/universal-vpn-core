# Universal VPN Core 0.98b

[English](#english)  /  [Русский](#русский)  /  [SHA-256](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.98b/SHA256SUMS)

## English

### What changed since 0.971b

- **Traffic chart.** Choose 1, 2, 4 or 8 seconds of averaging. The default is 4 seconds. The chart keeps live samples and shows peaks. Select 1 second for the unsmoothed view.
- **Quick setup.** Test a new connection before applying a draft. The wizard uses the same DNS editor as the main panel.
- **Scenarios and clients.** Import or export one scenario as JSON. Filter clients by route or scenario and see which assignments have pending changes. New assignments use enabled VPN connections. Balancers are marked in route lists.
- **Access and diagnostics.** Editing access on one port preserves verified login mappings on other ports. Router speed tests offer Cloudflare and WTnet download sources.
- **System packages.** The image includes Alpine 3.25.1 with BusyBox 1.38.0-r13, apk-tools 3.0.15-r0 and musl 1.2.6-r9. ARM updates seven packages and x86 updates the two musl packages. The patched Mihomo v1.19.36 build is unchanged. Xray v26.12.31 and sing-box v1.14.13 are optional downloads in Components.

> **Moving to a new volume?** Use a password-protected portable backup with MRS files included. Panel users, network access restrictions and third-party RouterOS rules stay on their original device.

[Fresh installation](#install)  /  [Upgrade](#upgrade)  /  [First sign-in](#login)  /  [Emergency mode](#guard)  /  [Checks and recovery](#recovery)

> **New installations use Fail-open for IPv4.** If the container fails, intercepted traffic can go directly through your ISP. Existing installations keep their settings. An upgrade by itself does not install a missing monitor.

<a name="install"></a>

### Fresh installation on MikroTik

1. [Prepare RouterOS](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation#preflight). Keep a separate WinBox connection from the LAN. Back up the router off the device. Enable the Container package, `container=yes` and `fetch=yes`.
2. Verify the LAN and WAN interface lists and an enabled member of WAN. RouterOS DNS must accept requests from trusted LAN clients and answer `example.org` with a real IPv4 address independently of UvpnC. Restrict TCP and UDP port 53 to trusted networks before enabling `allow-remote-requests`. The installer does not change this global setting.
3. Choose **one** of the [installation commands](#commands). Both use GitHub for scripts. The Docker Hub option also needs registry access. Confirm the script name is free in **Files**, then paste the command into **WinBox → New Terminal**.
4. Check the image and drive. Press **Enter** to accept the suggested names, address and gateway or enter your own values. For offline installation keep `05-profile.rsc` beside steps 01–04. Open **Panel from LAN** and [create an administrator](#login).

**Docker Hub for image updates.** On successful installation, UvpnC sets the global RouterOS registry URL to `https://registry-1.docker.io` only if the URL, username and password are all empty. The approved RouterOS component upgrade uses the same check. Existing registry settings and hidden credentials are left untouched.

Full needs less RAM. UPX uses less disk space and needs at least 16 MiB free immediately after extraction on internal storage. Leave room for filesystem overhead, subscriptions, GeoDAT and logs. x86 and x86-64 are experimental.

<a name="upgrade"></a>

### Update an existing installation

Back up the panel and RouterOS off the device. Complete pending jobs and apply or discard drafts. Keep WinBox available without the VPN. The image switch briefly interrupts connections.

1. **On 0.971b**, sign in as an administrator. Open **Components → Check available versions** and update **Panel** to **0.98b**. Wait for startup and sign in again. This keeps your current Alpine packages and Mihomo. GitHub delivers the full TAR for a component update.
2. **To get the updated system packages**, select 0.98b in **Components → Container image** or update the installed packages in **Components**. Match the platform and Full or UPX variant. Docker Hub can reuse the cached Mihomo layer. It downloads the new base and panel. A GitHub TAR image update needs space for a second image.
3. Keep power connected. Do not reboot or unplug storage for at least five minutes and until the job finishes. [Check the result](#recovery) before changing monitoring.

**Docker Hub download from 0.971b in MiB** with the matching core in the cache. Sizes include the two changed compressed layers. They exclude metadata and disk space for extraction.

| Platform | Full | UPX |
|---|---:|---:|
| ARMv7 | 9.06 | 8.00 |
| ARM64 | 10.16 | 9.11 |
| x86 | 9.68 | 8.79 |
| x86-64 | 10.09 | 9.35 |

**Other starting points.** With 0.95rc, select 0.98b explicitly if needed. On stock 0.93b, Fix 1 or 0.94b, start with the panel and complete [first sign-in](#login) before switching the image. Legacy TUN installations need a [separate migration](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Image-migration#prepare). Do not run a fresh installer over an existing container.

<a name="profile"></a>

### Enable profile editing from the panel

New installations already include the profile. For an existing installation, the original marker on RouterOS determines compatibility. Supported stock markers are 0.91b, 0.92b, 0.93b, 0.94b, 0.95rc, 0.95b, 0.96b and 0.97b. Keep your backups off the router, including the original RouterOS scripts and marker. Allow 1 MiB free on the installation drive.

1. Update **Panel** to 0.98b in **Components**. Sign in with full access and finish any pending jobs or drafts. Open **Core settings → Container settings → Update RouterOS components**.
2. Review the check. UvpnC verifies the installation, bindings, original VETH worker and scripts 02–04. It stops on unexpected files or shared lists. A full image update alone also leaves the original RouterOS worker in place.
3. With the standard REST account, click **Prepare command → Copy command**. In the correct router’s **WinBox → Terminal**, paste the single command as an administrator and press Enter. UvpnC prepares the files for you. The command remains available in Container settings until executed, even after reopening the page. Your router password stays out of the panel. Where the REST account already has sufficient rights, confirm the restart in the panel.
4. The router backs up the old files, updates the worker and restarts the container. VPN connections will briefly drop. Keep power connected. After sign-in, reopen **Container settings** and check that names can be edited. If startup fails, the worker attempts to restore the previous files. If recovery is unconfirmed, check the RouterOS log and backup directory before retrying.

[Manual fallback for a stock 0.97b installation](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.971b/experiments/ax3-lab/INSTALL-PROFILE.md). The optional ZIP is only for a matching original 0.97b layout. Before moving a subnet, remove emergency monitoring and panel access restrictions, then review and restore the protections.

<a name="login"></a>

### First sign-in

If you already have a panel account, sign in with it. Otherwise open **First administrator**. For the standard container name, run the following command in the MikroTik terminal. If you chose a custom name, use the command shown in your panel.

```routeros
/container shell [find where name="universal-vpn-core"] cmd="/bin/cat /tmp/uvpnc-setup-code"
```

Keep the one-time code private. Enter it in the local panel, choose a username and set a separate password. A restart before registration changes the code. A new data volume opens Quick Setup. A configured volume opens the dashboard.

**New passwords** must contain 8–16 characters, including an uppercase letter, a lowercase letter and a digit from 0 to 9. Cyrillic letters are supported. Existing passwords continue to work.

<a name="guard"></a>

### Choose how RouterOS handles an outage

Open **Core settings → RouterOS → Emergency mode → Configure monitoring**. If Netwatch is absent, click **Install monitor** and confirm the policy and fallback DNS. Wait for the first successful checks. Manual installation from a file remains available as a fallback.

**Fail-open** permits direct Internet access during an outage. **Fail-closed** blocks direct WAN access for protected IPv4 clients under full capture. **Per client IP** applies this to selected clients. Selective capture only blocks VPN prefixes known to RouterOS. IPv6 is outside this guard. Check the policy before relying on it.

If RouterOS cannot confirm a DNS change, wait for the DNS check to recover. Select **Check mode** and compare the actual fallback DNS and protected clients before retrying. The DNS rules may already have changed while the client list stayed the same.

In **Security**, turn off network access restrictions before moving VETH, removing the container or rolling back to an older panel. Before changing VETH, returning to an incompatible image or using older removal scripts, review [monitor removal and USB recovery](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.98b/experiments/ax3-lab/ROUTEROS-GUARD.md). Keep the original installation scripts with the installation marker.

<a name="recovery"></a>

### Verify the result

Confirm **Panel 0.98b** in **Overview → System**. After a panel-only update the image keeps its earlier version. Check DNS and a new connection. **Diagnostics → Configuration** tests the load balancers used by the applied configuration and takes DNS exceptions into account.

If the old tab shows `401 Unauthorized`, reload the tab and sign in. Avoid a second install. If startup fails, the updater attempts rollback. Keep the backup and power connected, inspect the latest job under Components and [review recovery options](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Full-image-update#status).

---

## Русский

### Что изменилось с 0.971b

- **График трафика.** Выберите усреднение за 1, 2, 4 или 8 секунд. По умолчанию выбраны 4 секунды. График сохраняет частоту обновления и показывает пики. Режим 1 секунды отключает сглаживание.
- **Быстрая настройка.** Новое подключение можно проверить до применения черновика. В мастере доступен тот же редактор DNS, что и в основной панели.
- **Сценарии и клиенты.** Отдельный сценарий можно сохранить в JSON и импортировать. Фильтры по маршруту и сценарию помогают найти клиентов и увидеть неприменённые изменения. Новые назначения доступны для включённых VPN. Балансировщики отмечены в списках маршрутов.
- **Доступ и диагностика.** При изменении доступа на одном порту сохраняются проверенные настройки входа на других портах. Для теста скорости с роутера доступны источники Cloudflare и WTnet.
- **Системные пакеты.** В образ входит Alpine 3.25.1 с BusyBox 1.38.0-r13, apk-tools 3.0.15-r0 и musl 1.2.6-r9. На ARM обновлены семь пакетов, на x86 оба пакета musl. Сборка Mihomo v1.19.36 с патчами UvpnC сохранена. Xray v26.12.31 и sing-box v1.14.13 доступны для отдельной установки в «Компонентах».

> **Перенос на новый том.** Выберите переносимую копию с паролем и включите файлы MRS. Пользователи панели, сетевые ограничения доступа и сторонние правила RouterOS остаются на исходном устройстве.

[Чистая установка](#установка)  /  [Обновление](#обновление)  /  [Первый вход](#вход)  /  [Аварийный режим](#защита)  /  [Проверка и восстановление](#проверка)

> **При чистой установке для IPv4 включается Fail-open.** Если контейнер перестанет отвечать, перехватываемый трафик сможет выйти через провайдера напрямую. При обновлении сохраняются существующие настройки. Если контроля не было, он не включится автоматически.

<a name="установка"></a>

### Чистая установка на MikroTik

1. [Подготовьте RouterOS](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Установка#preflight). Оставьте отдельное подключение через WinBox из локальной сети. Сохраните копию настроек роутера на компьютере. Включите пакет Container, `container=yes` и `fetch=yes`.
2. Проверьте списки интерфейсов LAN и WAN. В WAN нужен активный участник. DNS роутера должен принимать запросы локальных клиентов и без UvpnC возвращать реальный IPv4 для `example.org`. До включения `allow-remote-requests` ограничьте доступ к порту 53 по TCP и UDP доверенными сетями. Установщик сам эту общую настройку не меняет.
3. Выберите **одну** из [команд установки](#commands). Оба способа используют GitHub для скриптов. Для Docker Hub нужен также доступ к реестру. Проверьте, что имя скрипта свободно в **Files**, и вставьте команду в **WinBox → New Terminal**.
4. Сверьте образ и накопитель. Нажмите **Enter** для выбора предложенных имён, адреса и шлюза или укажите свои значения. При установке из локальных файлов сохраните `05-profile.rsc` рядом с шагами 01–04. Откройте адрес **Panel from LAN** и [создайте администратора](#вход).

**Docker Hub для обновлений образа.** После успешной установки UvpnC указывает в общих настройках RouterOS адрес `https://registry-1.docker.io`, только если адрес реестра, логин и пароль пусты. При подтверждённом обновлении компонентов RouterOS действует та же проверка. Если реестр уже задан или учётные данные скрыты, настройки сохраняются.

Full требует меньше ОЗУ. UPX экономит место на диске. При установке UPX на внутреннюю память сразу после распаковки должно оставаться не менее 16 МиБ. Учтите место под файловую систему, подписки, GeoDAT и логи. Варианты x86 и x86-64 экспериментальные.

<a name="обновление"></a>

### Обновление действующего контейнера

Сохраните копии панели и RouterOS вне устройства. Завершите задания, примените или отмените черновики. Оставьте доступ через WinBox независимо от VPN. Переключение образа ненадолго прервёт соединения.

1. **На 0.971b** войдите с полными правами. Откройте **Компоненты → Проверить доступные версии** и обновите **панель до 0.98b**. Дождитесь запуска и войдите снова. Текущие пакеты Alpine и Mihomo сохранятся. Для обновления компонента с GitHub загружается весь TAR.
2. **Чтобы получить новые системные пакеты**, выберите 0.98b в разделе **Компоненты → Образ контейнера** или обновите установленные пакеты на вкладке «Компоненты». Сверьте архитектуру и вариант Full или UPX. Docker Hub загрузит базу и панель, если слой Mihomo сохранился в кеше. При замене образа из GitHub TAR нужно место под второй образ.
3. Не отключайте питание или диск и не перезагружайте роутер минимум пять минут с начала операции и до подтверждения завершения. [Проверьте результат](#проверка) до настройки аварийного режима.

**Загрузка с Docker Hub при переходе с 0.971b, МиБ.** Значения учитывают два изменённых сжатых слоя при наличии соответствующего ядра в кеше. Метаданные и место для распаковки в таблицу не входят.

| Платформа | Full | UPX |
|---|---:|---:|
| ARMv7 | 9,06 | 8,00 |
| ARM64 | 10,16 | 9,11 |
| x86 | 9,68 | 8,79 |
| x86-64 | 10,09 | 9,35 |

**Другие исходные версии.** На 0.95rc при необходимости явно выберите 0.98b. На штатных 0.93b, Fix 1 или 0.94b начните с панели и выполните [первый вход](#вход) до смены образа. Для старых установок с TUN нужен [отдельный перенос](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Перенос-образа#prepare). Не запускайте чистую установку поверх работающего контейнера.

<a name="профиль"></a>

### Как включить редактирование профиля из панели

При чистой установке профиль уже включён. Для существующей установки совместимость определяет исходный маркер RouterOS. Поддерживаются штатные маркеры 0.91b, 0.92b, 0.93b, 0.94b, 0.95rc, 0.95b, 0.96b и 0.97b. Сохраните на компьютере резервные копии, включая исходные скрипты и маркер. На диске установки нужен 1 МиБ свободного места.

1. В «Компонентах» обновите **панель** до 0.98b. Войдите с полными правами и завершите ожидающие задачи и черновики. Откройте **Настройки ядра → Настройки контейнера → Обновить компоненты RouterOS**.
2. Проверьте результат сверки. UvpnC проверяет привязки, штатный обработчик VETH и файлы 02–04. При изменённых скриптах или общих списках операция останавливается. Обновление самого образа также сохраняет прежний обработчик RouterOS.
3. При штатных правах REST нажмите **Подготовить команду → Копировать команду**. Войдите в **WinBox → Терминал** нужного роутера под администратором, вставьте одну команду и нажмите Enter. Файлы подготовит панель. Команда доступна в настройках контейнера до выполнения, в том числе после повторного открытия страницы. Вводить пароль RouterOS в панели не нужно. Если прав REST уже достаточно, подтвердите перезапуск прямо в панели.
4. Роутер сохранит резервную копию, обновит обработчик и перезапустит контейнер. VPN ненадолго отключится. Не выключайте питание. После входа откройте «Настройки контейнера» и проверьте доступность полей имён. При ошибке запуска обработчик попытается восстановить прежние файлы. Если восстановление не подтверждено, перед повторной попыткой проверьте журнал RouterOS и каталог резервной копии.

[Ручной резервный способ для штатной 0.97b](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.971b/experiments/ax3-lab/INSTALL-PROFILE.md). Дополнительный ZIP предназначен только для подходящей исходной установки 0.97b. Перед переносом подсети снимите аварийную политику и ограничения доступа к панели. После переноса проверьте и восстановите защиту.

<a name="вход"></a>

### Первый вход

Если учётная запись панели уже есть, войдите под ней. Иначе откройте **Первый администратор**. Для штатного имени контейнера выполните в терминале MikroTik команду ниже. Если вы задали своё имя контейнера, скопируйте команду из своей панели.

```routeros
/container shell [find where name="universal-vpn-core"] cmd="/bin/cat /tmp/uvpnc-setup-code"
```

Не передавайте одноразовый код другим. Введите его в локальной панели, задайте имя и отдельный пароль. При перезапуске до регистрации код изменится. На новом томе откроется мастер настройки, на настроенном — главная страница.

**Новый пароль** должен содержать от 8 до 16 символов, в том числе заглавную и строчную буквы и хотя бы одну цифру от 0 до 9. Можно использовать кириллицу. Старые пароли продолжат работать.

<a name="защита"></a>

### Выберите поведение RouterOS при отказе

Откройте **Настройки ядра → RouterOS → Аварийный режим → Настроить контроль**. Если Netwatch отсутствует, нажмите **Установить контроль**, подтвердите режим и резервный DNS. Дождитесь первых успешных проверок. Ручная установка из файла остаётся запасным вариантом.

**Fail-open** разрешает прямой выход при отказе. **Fail-closed** при полном перехвате блокирует прямой выход через WAN для защищённых IPv4-клиентов. Режим **Индивидуально по IP** позволяет выбрать устройства. При выборочном перехвате блокируются только VPN-префиксы, известные RouterOS. Контроль не распространяется на IPv6.

Если не удалось подтвердить смену DNS, дождитесь устойчивой работы DNS и нажмите **Проверить режим**. Перед повтором сверьте резервный DNS и защищённых клиентов. Правила DNS уже могли измениться, а список клиентов остаться прежним.

Перед сменой VETH, удалением контейнера или возвратом к старой панели отключите ограничения доступа в разделе **Безопасность**. Перед сменой VETH, возвратом к несовместимому образу или запуском старых скриптов удаления прочитайте [о снятии контроля и восстановлении USB](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.98b/experiments/ax3-lab/ROUTEROS-GUARD.md). Сохраните скрипты исходной установки вместе с её маркером.

<a name="проверка"></a>

### Проверка результата

В разделе **Главная → Система** убедитесь, что указана **панель 0.98b**. После обновления только панели версия образа останется прежней. Проверьте DNS и новое соединение. **Диагностика → Конфигурация** проверяет задействованные балансировщики и учитывает исключения DNS.

Если в старой вкладке видна ошибка `401 Unauthorized`, обновите вкладку и войдите в панель. Не запускайте установку повторно. При сбое запуска система попытается выполнить откат. Сохраните резервную копию, не отключайте питание, проверьте последнее задание в «Компонентах» и [варианты восстановления](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Обновление-образа#status).

---

<a name="commands"></a>

## Installation commands / Команды установки

**Docker Hub**

```routeros
{ /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/v0.98b/version/0.98b/universal-vpn/install-dockerhub.rsc" dst-path="uvpn-hub-098b.rsc" check-certificate=yes; /import file-name="uvpn-hub-098b.rsc" }
```

**GitHub TAR**

```routeros
{ /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/v0.98b/version/0.98b/universal-vpn/install-latest.rsc" dst-path="uvpn-menu-098b.rsc" check-certificate=yes; /import file-name="uvpn-menu-098b.rsc" }
```
