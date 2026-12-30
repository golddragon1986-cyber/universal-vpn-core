# Universal VPN Core 0.96b

[English](#english)  /  [Русский](#русский)  /  [SHA-256](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.96b/SHA256SUMS)

## English

[Fresh installation](#install)  /  [Upgrade](#upgrade)  /  [First sign-in](#login)  /  [Emergency mode](#guard)  /  [Checks and recovery](#recovery)

> **New installations use Fail-open for IPv4.** If the container fails, intercepted traffic can go directly through your ISP. Existing installations keep their settings. An upgrade by itself does not install a missing monitor.

<a name="install"></a>

### Fresh installation on MikroTik

1. [Prepare RouterOS](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation#preflight). Keep a separate WinBox connection from the LAN. Back up the router off the device. Enable the Container package, `container=yes` and `fetch=yes`.
2. Verify the LAN and WAN interface lists and an enabled member of WAN. RouterOS DNS must accept requests from trusted LAN clients and answer `example.org` with a real IPv4 address independently of UvpnC. Restrict TCP and UDP port 53 to trusted networks before enabling `allow-remote-requests`. The installer does not change this global setting.
3. Choose **one** of the [installation commands](#commands). Both use GitHub for scripts. The Docker Hub option also needs registry access. Confirm the script name is free in **Files**, then paste the command into **WinBox → New Terminal**.
4. Verify the image and drive. Press **Enter** to accept or enter **0** to cancel. Open the **Panel from LAN** address and [create an administrator](#login).

Full needs less RAM. UPX uses less disk space and needs at least 16 MiB free immediately after extraction on internal storage. Leave room for filesystem overhead, subscriptions, GeoDAT and logs. x86 and x86-64 are experimental.

<a name="upgrade"></a>

### Update an existing installation

Back up the panel and RouterOS off the device. Complete pending jobs and apply or discard drafts. Keep WinBox available without the VPN. The image switch briefly interrupts connections.

1. **On 0.95b**, sign in with full access. Open **Components → Check available versions**. Update **Panel** to **0.96b**, wait for startup and reload the tab. The image is still 0.95b. Existing panel accounts remain valid.
2. Back in **Components**, check the **Container image**. Match the target 0.96b, architecture, Full or UPX, storage and available RAM. Use **Choose version** to select the exact release if necessary. Docker Hub can reuse unchanged layers. **GitHub TAR** requires room for a second image. Confirm once.
3. Keep power connected. Do not reboot or unplug storage for at least five minutes and until the job finishes. [Check the result](#recovery) before changing monitoring.

**Other starting points.** With 0.95rc, select 0.96b explicitly if needed. On stock 0.93b, Fix 1 or 0.94b, start with the panel and complete [first sign-in](#login) before switching the image. Legacy TUN installations need a [separate migration](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Image-migration#prepare). Do not run a fresh installer over an existing container.

<a name="login"></a>

### First sign-in

If you already have a panel account, sign in with it. Otherwise open **First administrator**. For the standard container name, run the following command in the MikroTik terminal.

```routeros
/container shell [find where name="universal-vpn-core"] cmd="/bin/cat /tmp/uvpnc-setup-code"
```

Keep the one-time code private. Enter it in the local panel, choose a username and set a separate password. A restart before registration changes the code. A new data volume opens Quick Setup. A configured volume opens the dashboard.

**New passwords** must contain 8–16 characters, including an uppercase letter, a lowercase letter and a digit from 0 to 9. Cyrillic letters are supported. Existing passwords continue to work.

<a name="guard"></a>

### Choose how RouterOS handles an outage

Open **Core status → RouterOS → Emergency mode → Configure monitoring**. After an upgrade, if Netwatch is missing, choose **Install monitor** and review the generated RouterOS file. Upload it to Files and use the command shown in your panel as an administrator. For an existing monitor, change the failure policy and fallback DNS directly in the panel. Check the mode after applying.

**Fail-open** permits direct Internet access during an outage. **Fail-closed** blocks direct WAN access for protected IPv4 clients under full capture. **Per client IP** applies this to selected clients. Selective capture only blocks VPN prefixes known to RouterOS. IPv6 is outside this guard. Check the policy before relying on it.

If RouterOS cannot confirm a DNS change, wait for the DNS check to recover. Select **Check mode** and compare the actual fallback DNS and protected clients before retrying. The DNS rules may already have changed while the client list stayed the same.

Before changing VETH, returning to an incompatible image or using older removal scripts, review [monitor removal and USB recovery](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.96b/experiments/ax3-lab/ROUTEROS-GUARD.md). Keep the original installation scripts with the installation marker.

<a name="recovery"></a>

### Verify the result

Confirm that **Overview → System** shows 0.96b for both Panel and Image. Check DNS, a new VPN connection, settings and traffic totals. Run **Diagnostics → Configuration** and review the eight checks. The panel retains the most recent report. The queue holds reports for the last 100 completed commands.

If the old tab shows `401 Unauthorized`, reload the tab and sign in. Avoid a second install. If startup fails, the updater attempts rollback. Keep the backup and power connected, inspect the latest job under Components and [review recovery options](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Full-image-update#status).

---

## Русский

[Чистая установка](#установка)  /  [Обновление](#обновление)  /  [Первый вход](#вход)  /  [Аварийный режим](#защита)  /  [Проверка и восстановление](#проверка)

> **При чистой установке для IPv4 включается Fail-open.** Если контейнер перестанет отвечать, перехватываемый трафик сможет выйти через провайдера напрямую. При обновлении сохраняются существующие настройки. Если контроля не было, он не включится автоматически.

<a name="установка"></a>

### Чистая установка на MikroTik

1. [Подготовьте RouterOS](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Установка#preflight). Оставьте отдельное подключение через WinBox из локальной сети. Сохраните копию настроек роутера на компьютере. Включите пакет Container, `container=yes` и `fetch=yes`.
2. Проверьте списки интерфейсов LAN и WAN. В WAN нужен активный участник. DNS роутера должен принимать запросы локальных клиентов и без UvpnC возвращать реальный IPv4 для `example.org`. До включения `allow-remote-requests` ограничьте доступ к порту 53 по TCP и UDP доверенными сетями. Установщик сам эту общую настройку не меняет.
3. Выберите **одну** из [команд установки](#commands). Оба способа используют GitHub для скриптов. Для Docker Hub нужен также доступ к реестру. Проверьте, что имя скрипта свободно в **Files**, и вставьте команду в **WinBox → New Terminal**.
4. Сверьте образ и накопитель. Нажмите **Enter** для подтверждения или введите **0** для отмены. Откройте адрес из строки **Panel from LAN** и [создайте администратора](#вход).

Full требует меньше ОЗУ. UPX экономит место на диске. При установке UPX на внутреннюю память сразу после распаковки должно оставаться не менее 16 МиБ. Учтите место под файловую систему, подписки, GeoDAT и логи. Варианты x86 и x86-64 экспериментальные.

<a name="обновление"></a>

### Обновление действующего контейнера

Сохраните копии панели и RouterOS вне устройства. Завершите задания, примените или отмените черновики. Оставьте доступ через WinBox независимо от VPN. Переключение образа ненадолго прервёт соединения.

1. **На 0.95b** войдите с полными правами. Откройте **Компоненты → Проверить доступные версии**. Обновите **панель до 0.96b**, дождитесь запуска и обновите вкладку. Образ пока останется 0.95b. Существующие учётные записи сохранятся.
2. Вернитесь в **Компоненты** и нажмите **Проверить / обновить образ**. При необходимости нажмите **Выбрать версию**. Сверьте цель 0.96b, архитектуру, вариант Full или UPX, диск и свободную ОЗУ. Docker Hub может повторно использовать сохранённые слои. Для **GitHub TAR** нужно место под второй образ. Подтвердите установку один раз.
3. Не отключайте питание или диск и не перезагружайте роутер минимум пять минут с начала операции и до подтверждения завершения. [Проверьте результат](#проверка) до настройки аварийного режима.

**Другие исходные версии.** На 0.95rc при необходимости явно выберите 0.96b. На штатных 0.93b, Fix 1 или 0.94b начните с панели и выполните [первый вход](#вход) до смены образа. Для старых установок с TUN нужен [отдельный перенос](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Перенос-образа#prepare). Не запускайте чистую установку поверх работающего контейнера.

<a name="вход"></a>

### Первый вход

Если учётная запись панели уже есть, войдите под ней. Иначе откройте **Первый администратор**. Для штатного имени контейнера выполните в терминале MikroTik команду ниже.

```routeros
/container shell [find where name="universal-vpn-core"] cmd="/bin/cat /tmp/uvpnc-setup-code"
```

Не передавайте одноразовый код другим. Введите его в локальной панели, задайте имя и отдельный пароль. При перезапуске до регистрации код изменится. На новом томе откроется мастер настройки, на настроенном — главная страница.

**Новый пароль** должен содержать от 8 до 16 символов, в том числе заглавную и строчную буквы и хотя бы одну цифру от 0 до 9. Можно использовать кириллицу. Старые пароли продолжат работать.

<a name="защита"></a>

### Выберите поведение RouterOS при отказе

Откройте **Состояние ядра → RouterOS → Аварийный режим → Настроить контроль**. Если после обновления Netwatch отсутствует, выберите **Установить контроль**, проверьте и скачайте подготовленный файл, загрузите его в Files и выполните показанную команду от имени администратора MikroTik. Если контроль уже установлен, режим и резервный DNS можно изменить прямо в панели. После применения нажмите **Проверить режим**.

**Fail-open** разрешает прямой выход при отказе. **Fail-closed** при полном перехвате блокирует прямой выход через WAN для защищённых IPv4-клиентов. Режим **Индивидуально по IP** позволяет выбрать устройства. При выборочном перехвате блокируются только VPN-префиксы, известные RouterOS. Контроль не распространяется на IPv6.

Если не удалось подтвердить смену DNS, дождитесь устойчивой работы DNS и нажмите **Проверить режим**. Перед повтором сверьте резервный DNS и защищённых клиентов. Правила DNS уже могли измениться, а список клиентов остаться прежним.

Перед сменой VETH, возвратом к несовместимому образу или запуском старых скриптов удаления прочитайте [о снятии контроля и восстановлении USB](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.96b/experiments/ax3-lab/ROUTEROS-GUARD.md). Сохраните скрипты исходной установки вместе с её маркером.

<a name="проверка"></a>

### Проверка результата

Проверьте **Главная → Система**. И у панели, и у образа должна быть версия 0.96b. Сверьте DNS, новое VPN-соединение, настройки и счётчики. Запустите **Диагностика → Конфигурация** и просмотрите восемь проверок. Панель хранит последний отчёт. В очереди доступны отчёты о ста последних завершённых командах.

Если в старой вкладке видна ошибка `401 Unauthorized`, обновите вкладку и войдите в панель. Не запускайте установку повторно. При сбое запуска система попытается выполнить откат. Сохраните резервную копию, не отключайте питание, проверьте последнее задание в «Компонентах» и [варианты восстановления](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Обновление-образа#status).

---

<a name="commands"></a>

## Installation commands / Команды установки

**Docker Hub**

```routeros
{ /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/v0.96b/version/0.96b/universal-vpn/install-dockerhub.rsc" dst-path="uvpn-hub-096b.rsc" check-certificate=yes; /import file-name="uvpn-hub-096b.rsc" }
```

**GitHub TAR**

```routeros
{ /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/v0.96b/version/0.96b/universal-vpn/install-latest.rsc" dst-path="uvpn-menu-096b.rsc" check-certificate=yes; /import file-name="uvpn-menu-096b.rsc" }
```
