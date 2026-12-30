# Universal VPN Core 0.97b

[English](#english)  /  [Русский](#русский)  /  [SHA-256](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.97b/SHA256SUMS)

## English

### What changed since 0.96b

- **Panel access.** In Security, you can allow sign-in or show only the visitor’s own traffic totals by IPv4 address, subnet and port. Restrictions are off by default. When enabled, the most specific rule on each port wins.
- **Backups.** After confirmation, the panel rebuilds managed UvpnC rules and routes for the destination router and applies the saved emergency policy. You can resume an interrupted RouterOS step without reapplying core settings.
- **Rule conflicts.** Restore fixes unambiguous differences immediately. A separate dialog lets you review conflicts and confirm which extra rules to disable.
- **Emergency mode.** If monitoring was missing after an upgrade, you can now install Netwatch directly from Core status. With Fail-open, traffic may go directly through your ISP if the container fails.
- **Diagnostics.** Checks cover only load balancers used by the applied configuration, including fallback groups. DNS checks account for RealIP and FakeIP exceptions.

> **Moving to a new volume?** Use a password-protected portable backup with MRS files included. Panel users, network access restrictions and third-party RouterOS rules stay on their original device.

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

1. **On 0.96b**, sign in as an administrator. Open **Components → Check available versions**. Update **Panel** to **0.97b**, wait for startup and sign in again. This provides the new features with your existing image and Mihomo.
2. **Optional full image update.** To update the image version as well, choose 0.97b under **Components → Container image**. Match the architecture, Full or UPX variant, storage and available RAM. Docker Hub can reuse cached base and core layers. GitHub TAR requires room for a second image.
3. Keep power connected. Do not reboot or unplug storage for at least five minutes and until the job finishes. [Check the result](#recovery) before changing monitoring.

**Other starting points.** With 0.95rc, select 0.97b explicitly if needed. On stock 0.93b, Fix 1 or 0.94b, start with the panel and complete [first sign-in](#login) before switching the image. Legacy TUN installations need a [separate migration](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Image-migration#prepare). Do not run a fresh installer over an existing container.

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

Open **Core status → RouterOS → Emergency mode → Configure monitoring**. If Netwatch is absent, click **Install monitor** and confirm the policy and fallback DNS. Wait for the first successful checks. Manual installation from a file remains available as a fallback.

**Fail-open** permits direct Internet access during an outage. **Fail-closed** blocks direct WAN access for protected IPv4 clients under full capture. **Per client IP** applies this to selected clients. Selective capture only blocks VPN prefixes known to RouterOS. IPv6 is outside this guard. Check the policy before relying on it.

If RouterOS cannot confirm a DNS change, wait for the DNS check to recover. Select **Check mode** and compare the actual fallback DNS and protected clients before retrying. The DNS rules may already have changed while the client list stayed the same.

In **Security**, turn off network access restrictions before moving VETH, removing the container or rolling back to an older panel. Before changing VETH, returning to an incompatible image or using older removal scripts, review [monitor removal and USB recovery](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.97b/experiments/ax3-lab/ROUTEROS-GUARD.md). Keep the original installation scripts with the installation marker.

<a name="recovery"></a>

### Verify the result

Confirm **Panel 0.97b** in **Overview → System**. After a panel-only update the image keeps its earlier version. Check DNS and a new connection. **Diagnostics → Configuration** tests the load balancers used by the applied configuration and takes DNS exceptions into account.

If the old tab shows `401 Unauthorized`, reload the tab and sign in. Avoid a second install. If startup fails, the updater attempts rollback. Keep the backup and power connected, inspect the latest job under Components and [review recovery options](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Full-image-update#status).

---

## Русский

### Что изменилось с 0.96b

- **Доступ к панели.** В разделе «Безопасность» для IPv4-адреса или подсети и порта можно разрешить вход либо показывать только статистику трафика посетителя. По умолчанию ограничения выключены. На одном порту приоритет у самой узкой сети.
- **Резервные копии.** После подтверждения панель восстанавливает правила и маршруты UvpnC с учётом сети нового роутера и применяет сохранённый аварийный режим. Прерванный этап RouterOS можно завершить без повторного применения настроек ядра.
- **Конфликты правил.** Кнопка «Восстановить» сразу исправляет однозначные расхождения. В отдельном окне можно просмотреть конфликты, отметить лишние правила и подтвердить их отключение.
- **Аварийный режим.** Если после обновления контроль отсутствует, Netwatch можно установить прямо из раздела «Состояние ядра». При отказе контейнера в режиме Fail-open трафик может идти напрямую через провайдера.
- **Диагностика.** Панель проверяет только те балансировщики, которые использует текущая конфигурация, включая резервные группы. Проверка DNS учитывает правила и исключения для RealIP и FakeIP.

> **Перенос на новый том.** Выберите переносимую копию с паролем и включите файлы MRS. Пользователи панели, сетевые ограничения доступа и сторонние правила RouterOS остаются на исходном устройстве.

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

1. **На 0.96b** войдите с полными правами. Откройте **Компоненты → Проверить доступные версии**. Обновите **панель до 0.97b**, дождитесь запуска и войдите снова. Все новые функции доступны с установленным образом и прежним ядром Mihomo.
2. **Обновление образа по желанию.** Чтобы сменить версию самого образа, в разделе **Компоненты → Образ контейнера** выберите 0.97b. Сверьте архитектуру, вариант Full или UPX, диск и свободную ОЗУ. Docker Hub может повторно использовать сохранённые слои базы и ядра. Для GitHub TAR нужно место под второй образ.
3. Не отключайте питание или диск и не перезагружайте роутер минимум пять минут с начала операции и до подтверждения завершения. [Проверьте результат](#проверка) до настройки аварийного режима.

**Другие исходные версии.** На 0.95rc при необходимости явно выберите 0.97b. На штатных 0.93b, Fix 1 или 0.94b начните с панели и выполните [первый вход](#вход) до смены образа. Для старых установок с TUN нужен [отдельный перенос](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Перенос-образа#prepare). Не запускайте чистую установку поверх работающего контейнера.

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

Откройте **Состояние ядра → RouterOS → Аварийный режим → Настроить контроль**. Если Netwatch отсутствует, нажмите **Установить контроль**, подтвердите режим и резервный DNS. Дождитесь первых успешных проверок. Ручная установка из файла остаётся запасным вариантом.

**Fail-open** разрешает прямой выход при отказе. **Fail-closed** при полном перехвате блокирует прямой выход через WAN для защищённых IPv4-клиентов. Режим **Индивидуально по IP** позволяет выбрать устройства. При выборочном перехвате блокируются только VPN-префиксы, известные RouterOS. Контроль не распространяется на IPv6.

Если не удалось подтвердить смену DNS, дождитесь устойчивой работы DNS и нажмите **Проверить режим**. Перед повтором сверьте резервный DNS и защищённых клиентов. Правила DNS уже могли измениться, а список клиентов остаться прежним.

Перед сменой VETH, удалением контейнера или возвратом к старой панели отключите ограничения доступа в разделе **Безопасность**. Перед сменой VETH, возвратом к несовместимому образу или запуском старых скриптов удаления прочитайте [о снятии контроля и восстановлении USB](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.97b/experiments/ax3-lab/ROUTEROS-GUARD.md). Сохраните скрипты исходной установки вместе с её маркером.

<a name="проверка"></a>

### Проверка результата

В разделе **Главная → Система** убедитесь, что указана **панель 0.97b**. После обновления только панели версия образа останется прежней. Проверьте DNS и новое соединение. **Диагностика → Конфигурация** проверяет задействованные балансировщики и учитывает исключения DNS.

Если в старой вкладке видна ошибка `401 Unauthorized`, обновите вкладку и войдите в панель. Не запускайте установку повторно. При сбое запуска система попытается выполнить откат. Сохраните резервную копию, не отключайте питание, проверьте последнее задание в «Компонентах» и [варианты восстановления](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Обновление-образа#status).

---

<a name="commands"></a>

## Installation commands / Команды установки

**Docker Hub**

```routeros
{ /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/v0.97b/version/0.97b/universal-vpn/install-dockerhub.rsc" dst-path="uvpn-hub-097b.rsc" check-certificate=yes; /import file-name="uvpn-hub-097b.rsc" }
```

**GitHub TAR**

```routeros
{ /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/v0.97b/version/0.97b/universal-vpn/install-latest.rsc" dst-path="uvpn-menu-097b.rsc" check-certificate=yes; /import file-name="uvpn-menu-097b.rsc" }
```
