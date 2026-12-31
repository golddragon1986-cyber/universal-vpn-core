# Universal VPN Core 0.971b

[English](#english)  /  [Русский](#русский)  /  [SHA-256](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.971b/SHA256SUMS)

## English

### What changed since 0.97b

- **Installation profile.** Choose the container, VETH, bridge, mount list, environment list, LAN address list and REST user names. Press Enter to keep a default. The installer also checks the VETH subnet and gateway.
- **Container settings.** Open **Core status → Container settings** and choose **Check and configure**. Review the proposed changes before confirming the restart.
- **Diagnostics.** UvpnC compares seven RouterOS names with the saved profile. **Restore names** asks for confirmation and stops if ownership is unclear or a name is taken.
- **Compatibility.** Checks now recognize paired data and root directories on the same drive and earlier Netwatch scripts. Shared objects are protected from accidental renaming.

> **Moving to a new volume?** Use a password-protected portable backup with MRS files included. Panel users, network access restrictions and third-party RouterOS rules stay on their original device.

[Fresh installation](#install)  /  [Upgrade](#upgrade)  /  [First sign-in](#login)  /  [Emergency mode](#guard)  /  [Checks and recovery](#recovery)

> **New installations use Fail-open for IPv4.** If the container fails, intercepted traffic can go directly through your ISP. Existing installations keep their settings. An upgrade by itself does not install a missing monitor.

<a name="install"></a>

### Fresh installation on MikroTik

1. [Prepare RouterOS](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation#preflight). Keep a separate WinBox connection from the LAN. Back up the router off the device. Enable the Container package, `container=yes` and `fetch=yes`.
2. Verify the LAN and WAN interface lists and an enabled member of WAN. RouterOS DNS must accept requests from trusted LAN clients and answer `example.org` with a real IPv4 address independently of UvpnC. Restrict TCP and UDP port 53 to trusted networks before enabling `allow-remote-requests`. The installer does not change this global setting.
3. Choose **one** of the [installation commands](#commands). Both use GitHub for scripts. The Docker Hub option also needs registry access. Confirm the script name is free in **Files**, then paste the command into **WinBox → New Terminal**.
4. Check the image and drive. Press **Enter** to accept the suggested names, address and gateway or enter your own values. For offline installation keep `05-profile.rsc` beside steps 01–04. Open **Panel from LAN** and [create an administrator](#login).

Full needs less RAM. UPX uses less disk space and needs at least 16 MiB free immediately after extraction on internal storage. Leave room for filesystem overhead, subscriptions, GeoDAT and logs. x86 and x86-64 are experimental.

<a name="upgrade"></a>

### Update an existing installation

Back up the panel and RouterOS off the device. Complete pending jobs and apply or discard drafts. Keep WinBox available without the VPN. The image switch briefly interrupts connections.

1. **On 0.97b**, sign in as an administrator. Under **Components → Check available versions**, update **Panel** to **0.971b**. Wait for startup and sign in again. Keep the existing Mihomo. [Profile editing on existing installations](#profile) requires the matching RouterOS worker.
2. **Optional full image update.** To update the image version as well, choose 0.971b under **Components → Container image**. Match the architecture, Full or UPX variant, storage and available RAM. Docker Hub can reuse cached base and core layers. GitHub TAR requires room for a second image.
3. Keep power connected. Do not reboot or unplug storage for at least five minutes and until the job finishes. [Check the result](#recovery) before changing monitoring.

**Other starting points.** With 0.95rc, select 0.971b explicitly if needed. On stock 0.93b, Fix 1 or 0.94b, start with the panel and complete [first sign-in](#login) before switching the image. Legacy TUN installations need a [separate migration](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Image-migration#prepare). Do not run a fresh installer over an existing container.

<a name="profile"></a>

### Enable profile editing on an existing 0.97b installation

This step is optional. Fresh 0.971b installations already include the profile. Updating the panel or image alone leaves the RouterOS worker in place. The installed marker determines compatibility, even when the version on the screen has changed.

1. Check that the **original** installation has standard names, an unshared volume ending in `/universal-vpn/data` and marker `uvpnc-0.97b`. Keep your original scripts and marker off the device. Update the panel to 0.971b and confirm REST connectivity.
2. Download [the 0.97b profile kit](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.971b/upgrade-profile-0.97b.zip), verify [SHA-256](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.971b/SHA256SUMS) and extract it. Copy steps **02–05 from this ZIP** to the existing installation directory. Put `upgrade-profile.rsc` in the root of Files. Leave steps 01 and 04 unexecuted.
3. In a single WinBox terminal, run the two commands below. Restart the container only after the success message. If a check fails, keep the old worker and restore the original companion files.

```routeros
:global uvpnEnableProfile "ENABLE"
/import file-name=upgrade-profile.rsc
```

Open **Core status → Container settings** to verify the profile. For other original releases, keep the current names. The ZIP checks the original marker and refuses a different installation. Before moving a subnet, remove emergency monitoring and panel access restrictions, then review and restore the protections. [Profile guide in Russian](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.971b/experiments/ax3-lab/INSTALL-PROFILE.md).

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

Open **Core status → RouterOS → Emergency mode → Configure monitoring**. If Netwatch is absent, click **Install monitor** and confirm the policy and fallback DNS. Wait for the first successful checks. Manual installation from a file remains available as a fallback.

**Fail-open** permits direct Internet access during an outage. **Fail-closed** blocks direct WAN access for protected IPv4 clients under full capture. **Per client IP** applies this to selected clients. Selective capture only blocks VPN prefixes known to RouterOS. IPv6 is outside this guard. Check the policy before relying on it.

If RouterOS cannot confirm a DNS change, wait for the DNS check to recover. Select **Check mode** and compare the actual fallback DNS and protected clients before retrying. The DNS rules may already have changed while the client list stayed the same.

In **Security**, turn off network access restrictions before moving VETH, removing the container or rolling back to an older panel. Before changing VETH, returning to an incompatible image or using older removal scripts, review [monitor removal and USB recovery](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.971b/experiments/ax3-lab/ROUTEROS-GUARD.md). Keep the original installation scripts with the installation marker.

<a name="recovery"></a>

### Verify the result

Confirm **Panel 0.971b** in **Overview → System**. After a panel-only update the image keeps its earlier version. Check DNS and a new connection. **Diagnostics → Configuration** tests the load balancers used by the applied configuration and takes DNS exceptions into account.

If the old tab shows `401 Unauthorized`, reload the tab and sign in. Avoid a second install. If startup fails, the updater attempts rollback. Keep the backup and power connected, inspect the latest job under Components and [review recovery options](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Full-image-update#status).

---

## Русский

### Что изменилось с 0.97b

- **Профиль установки.** Можно задать имена контейнера, VETH, моста, списков монтирования и переменных, адресного списка LAN и пользователя REST. Enter оставляет предложенное значение. Установщик также проверяет подсеть VETH и шлюз.
- **Настройки контейнера.** Откройте **Состояние ядра → Настройки контейнера** и нажмите **Проверить и настроить**. До подтверждения перезапуска панель покажет список изменений.
- **Диагностика.** Панель сверяет семь имён RouterOS с сохранённым профилем. Команда **Восстановить имена** запрашивает подтверждение. При конфликте имён или сомнениях в принадлежности объекта операция останавливается.
- **Совместимость.** Проверка учитывает парные каталоги данных и образа на одном диске и прежние скрипты Netwatch. Защита предотвращает случайное переименование общих объектов.

> **Перенос на новый том.** Выберите переносимую копию с паролем и включите файлы MRS. Пользователи панели, сетевые ограничения доступа и сторонние правила RouterOS остаются на исходном устройстве.

[Чистая установка](#установка)  /  [Обновление](#обновление)  /  [Первый вход](#вход)  /  [Аварийный режим](#защита)  /  [Проверка и восстановление](#проверка)

> **При чистой установке для IPv4 включается Fail-open.** Если контейнер перестанет отвечать, перехватываемый трафик сможет выйти через провайдера напрямую. При обновлении сохраняются существующие настройки. Если контроля не было, он не включится автоматически.

<a name="установка"></a>

### Чистая установка на MikroTik

1. [Подготовьте RouterOS](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Установка#preflight). Оставьте отдельное подключение через WinBox из локальной сети. Сохраните копию настроек роутера на компьютере. Включите пакет Container, `container=yes` и `fetch=yes`.
2. Проверьте списки интерфейсов LAN и WAN. В WAN нужен активный участник. DNS роутера должен принимать запросы локальных клиентов и без UvpnC возвращать реальный IPv4 для `example.org`. До включения `allow-remote-requests` ограничьте доступ к порту 53 по TCP и UDP доверенными сетями. Установщик сам эту общую настройку не меняет.
3. Выберите **одну** из [команд установки](#commands). Оба способа используют GitHub для скриптов. Для Docker Hub нужен также доступ к реестру. Проверьте, что имя скрипта свободно в **Files**, и вставьте команду в **WinBox → New Terminal**.
4. Сверьте образ и накопитель. Нажмите **Enter** для выбора предложенных имён, адреса и шлюза или укажите свои значения. При установке из локальных файлов сохраните `05-profile.rsc` рядом с шагами 01–04. Откройте адрес **Panel from LAN** и [создайте администратора](#вход).

Full требует меньше ОЗУ. UPX экономит место на диске. При установке UPX на внутреннюю память сразу после распаковки должно оставаться не менее 16 МиБ. Учтите место под файловую систему, подписки, GeoDAT и логи. Варианты x86 и x86-64 экспериментальные.

<a name="обновление"></a>

### Обновление действующего контейнера

Сохраните копии панели и RouterOS вне устройства. Завершите задания, примените или отмените черновики. Оставьте доступ через WinBox независимо от VPN. Переключение образа ненадолго прервёт соединения.

1. **На 0.97b** войдите с полными правами. Откройте **Компоненты → Проверить доступные версии**. Обновите **панель до 0.971b**, дождитесь запуска и войдите снова. Mihomo можно оставить прежним. Для [изменения имён на существующей установке](#профиль) нужен совместимый обработчик RouterOS.
2. **Обновление образа по желанию.** Чтобы сменить версию самого образа, в разделе **Компоненты → Образ контейнера** выберите 0.971b. Сверьте архитектуру, вариант Full или UPX, диск и свободную ОЗУ. Docker Hub может повторно использовать сохранённые слои базы и ядра. Для GitHub TAR нужно место под второй образ.
3. Не отключайте питание или диск и не перезагружайте роутер минимум пять минут с начала операции и до подтверждения завершения. [Проверьте результат](#проверка) до настройки аварийного режима.

**Другие исходные версии.** На 0.95rc при необходимости явно выберите 0.971b. На штатных 0.93b, Fix 1 или 0.94b начните с панели и выполните [первый вход](#вход) до смены образа. Для старых установок с TUN нужен [отдельный перенос](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Перенос-образа#prepare). Не запускайте чистую установку поверх работающего контейнера.

<a name="профиль"></a>

### Как включить редактирование профиля на действующей установке 0.97b

Это необязательный шаг. При чистой установке 0.971b профиль уже включён. После обновления панели или образа обработчик RouterOS остаётся прежним. Совместимость определяет маркер исходной установки.

1. Проверьте штатные имена, отдельный том с путём, оканчивающимся на `/universal-vpn/data`, и исходный маркер `uvpnc-0.97b`. Сохраните на компьютере исходные скрипты и маркер. Обновите панель до 0.971b и проверьте доступ к REST.
2. Скачайте [комплект для 0.97b](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.971b/upgrade-profile-0.97b.zip), сверьте [SHA-256](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.971b/SHA256SUMS) и распакуйте архив. Скопируйте шаги **02–05 из этого ZIP** в каталог действующей установки. Поместите `upgrade-profile.rsc` в корень Files. Не запускайте 01 или 04.
3. Выполните обе команды в одном терминале WinBox. После сообщения об успехе перезапустите контейнер. Если проверка не прошла, сохраните прежний обработчик и верните исходные файлы управления.

```routeros
:global uvpnEnableProfile "ENABLE"
/import file-name=upgrade-profile.rsc
```

Откройте **Состояние ядра → Настройки контейнера** и проверьте профиль. Для других исходных версий оставьте прежние имена. Скрипт проверяет маркер установки и откажется работать с другим выпуском. Перед переносом подсети снимите аварийную политику и ограничения доступа к панели. После переноса проверьте и восстановите защиту. [Подробная инструкция](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.971b/experiments/ax3-lab/INSTALL-PROFILE.md).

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

Откройте **Состояние ядра → RouterOS → Аварийный режим → Настроить контроль**. Если Netwatch отсутствует, нажмите **Установить контроль**, подтвердите режим и резервный DNS. Дождитесь первых успешных проверок. Ручная установка из файла остаётся запасным вариантом.

**Fail-open** разрешает прямой выход при отказе. **Fail-closed** при полном перехвате блокирует прямой выход через WAN для защищённых IPv4-клиентов. Режим **Индивидуально по IP** позволяет выбрать устройства. При выборочном перехвате блокируются только VPN-префиксы, известные RouterOS. Контроль не распространяется на IPv6.

Если не удалось подтвердить смену DNS, дождитесь устойчивой работы DNS и нажмите **Проверить режим**. Перед повтором сверьте резервный DNS и защищённых клиентов. Правила DNS уже могли измениться, а список клиентов остаться прежним.

Перед сменой VETH, удалением контейнера или возвратом к старой панели отключите ограничения доступа в разделе **Безопасность**. Перед сменой VETH, возвратом к несовместимому образу или запуском старых скриптов удаления прочитайте [о снятии контроля и восстановлении USB](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.971b/experiments/ax3-lab/ROUTEROS-GUARD.md). Сохраните скрипты исходной установки вместе с её маркером.

<a name="проверка"></a>

### Проверка результата

В разделе **Главная → Система** убедитесь, что указана **панель 0.971b**. После обновления только панели версия образа останется прежней. Проверьте DNS и новое соединение. **Диагностика → Конфигурация** проверяет задействованные балансировщики и учитывает исключения DNS.

Если в старой вкладке видна ошибка `401 Unauthorized`, обновите вкладку и войдите в панель. Не запускайте установку повторно. При сбое запуска система попытается выполнить откат. Сохраните резервную копию, не отключайте питание, проверьте последнее задание в «Компонентах» и [варианты восстановления](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Обновление-образа#status).

---

<a name="commands"></a>

## Installation commands / Команды установки

**Docker Hub**

```routeros
{ /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/v0.971b/version/0.971b/universal-vpn/install-dockerhub.rsc" dst-path="uvpn-hub-0971b.rsc" check-certificate=yes; /import file-name="uvpn-hub-0971b.rsc" }
```

**GitHub TAR**

```routeros
{ /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/v0.971b/version/0.971b/universal-vpn/install-latest.rsc" dst-path="uvpn-menu-0971b.rsc" check-certificate=yes; /import file-name="uvpn-menu-0971b.rsc" }
```
