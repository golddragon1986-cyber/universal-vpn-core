# Universal VPN Core 0.95

[English](#english)  /  [Русский](#русский)  /  [SHA-256](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.95b/SHA256SUMS)

## English

**0.95b is the regular 0.95 release.** The panel, GitHub and Docker Hub use the same build label. Check **Overview → System** for both **Panel** and **Image**.

[Fresh installation](#install)  /  [Update](#upgrade)  /  [First sign-in](#login)  /  [Recovery](#recovery)

<a name="install"></a>

### Fresh installation

For a new container, [prepare RouterOS](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Installation#preflight), back up your settings and keep separate WinBox access from the LAN. Select **one** of the [two installation commands](#commands). The router needs HTTPS access to GitHub for the scripts. Docker Hub also needs direct access to the registry.

Check that the script name is available in **Files**. Paste the command into **WinBox → New Terminal**. Verify the image and drive before pressing **Enter** or enter **0** to cancel. Open the **Panel from LAN** address and [create the administrator](#login).

<a name="upgrade"></a>

### Update an existing installation

Back up the panel and RouterOS off the device. Finish queued tasks and apply or discard drafts. Keep WinBox available independently of the VPN. The image switch interrupts VPN connections.

**From stock 0.93b, 0.93b Fix 1 or 0.94b**

1. Open **Components → Check available versions**. Update **Panel** to **0.95b** first. Wait for the panel to start and reload the browser tab. The image number stays unchanged at this stage.
2. [Sign in](#login). Confirm **Panel 0.95b** in **Overview → System**. If the panel is already at 0.95b, continue from here.
3. In **Components → Container image**, check for an update. Confirm that the target is **0.95b**, the architecture and Full or UPX match, and disk and RAM checks pass. Use Docker Hub or select **GitHub TAR** if there is space for a second image. Review the selected source and confirm once. The image includes Mihomo.
4. Keep power connected. Do not reboot for at least five minutes and until the operation finishes. Verify [the result](#recovery).

**From 0.95rc**

In **Components → Choose version**, explicitly select **0.95b**. The old RC compares the two labels in reverse order and can show **Downgrade image to 0.95b**. Check the target, build type, source and backup before confirming. The new panel sorts 0.95b after 0.95rc. Existing accounts remain on the data volume.

**Older or modified installations** require a [compatibility check](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Upgrade). Legacy TUN installations need a separate migration.

<a name="login"></a>

### First sign-in

If you already have a panel account, sign in with it. Otherwise open **First administrator**. For the standard container name, run the following command in the MikroTik terminal.

```routeros
/container shell [find where name="universal-vpn-core"] cmd="/bin/cat /tmp/uvpnc-setup-code"
```

Keep the one-time code private. Enter it in the local panel, choose a username and set a separate password. A restart before registration changes the code. A new data volume opens Quick Setup. A configured volume opens the dashboard.

**New passwords** must contain 8–16 characters, including an uppercase letter, a lowercase letter and a digit from 0 to 9. Cyrillic letters are supported. Existing passwords continue to work.

<a name="recovery"></a>

### Verify the update or recover

- **401 Unauthorized** in an older tab can mean the new panel is ready for sign-in. Reload the tab and sign in. The new updater resumes checking the saved job after sign-in. Do not repeat the installation while it is active.
- **Registry or integrity check failed.** Review the reported stage in **Components**. Check direct DNS and HTTPS access to Docker Hub. If necessary, download the diagnostic report. Keep file verification enabled.
- **After the switch**, verify **Panel 0.95b** and **Image 0.95b**, settings, traffic totals, DNS and a new connection. A login prompt alone does not confirm the update. If startup fails, the updater attempts rollback. Keep the temporary backup and power connected until the result is clear.

---

## Русский

**0.95b — обычный выпуск 0.95.** В панели, на GitHub и в Docker Hub используется одна метка сборки. На **Главной → Система** отдельно сверяйте строки **Панель** и **Образ**.

[Чистая установка](#установка)  /  [Обновление](#обновление)  /  [Первый вход](#вход)  /  [Проверка результата](#проверка)

<a name="установка"></a>

### Чистая установка

Для нового контейнера [подготовьте RouterOS](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Установка#preflight), сохраните резервную копию и оставьте отдельный доступ через WinBox из локальной сети. Выберите **одну** из [двух команд установки](#commands). Для скриптов нужен доступ к GitHub по HTTPS. Для Docker Hub требуется также прямой доступ к реестру.

В **Files** убедитесь, что имя скрипта свободно. Вставьте команду в **WinBox → New Terminal**. Сверьте образ и диск, нажмите **Enter** или введите **0** для отмены. Откройте адрес из строки **Panel from LAN** и [создайте администратора](#вход).

<a name="обновление"></a>

### Обновление действующего контейнера

Сохраните копии панели и RouterOS вне роутера. Дождитесь завершения заданий, примените или отмените черновики. Оставьте доступ через WinBox независимо от VPN. При смене образа VPN-соединения прервутся.

**Со штатных 0.93b, 0.93b Fix 1 и 0.94b**

1. Откройте **Компоненты → Проверить доступные версии**. Сначала обновите **панель до 0.95b**. Дождитесь её запуска и обновите вкладку браузера. Версия образа пока останется прежней.
2. [Войдите в панель](#вход). На **Главной → Система** проверьте, что в строке **Панель** указано **0.95b**. Если панель уже обновлена, начинайте с этого шага.
3. В разделе **Компоненты → Образ контейнера** нажмите **Проверить / обновить образ**. Сверьте цель **0.95b**, архитектуру, вариант Full или UPX, свободное место и ОЗУ. Источник по умолчанию — Docker Hub. Если хватает места для второго образа, можно выбрать **GitHub TAR**. Подтвердите установку один раз. Mihomo входит в образ.
4. Не отключайте питание и не перезагружайте роутер минимум пять минут с начала операции и до подтверждения завершения. [Проверьте результат](#проверка).

**С 0.95rc**

В **Компонентах** нажмите **Выбрать версию** и явно укажите **0.95b**. Прежняя панель сравнивает эти метки в обратном порядке и может показать кнопку **Откатить образ до 0.95b**. Перед подтверждением сверьте целевую версию, вариант сборки, источник и наличие резервной копии. В новой панели 0.95b следует после 0.95rc. Учётные записи сохраняются на томе данных.

**Для более ранних и изменённых установок** сначала [проверьте совместимость](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Обновление). Для старой схемы TUN нужен отдельный перенос данных.

<a name="вход"></a>

### Первый вход

Если учётная запись панели уже есть, войдите под ней. Иначе откройте **Первый администратор**. Для штатного имени контейнера выполните в терминале MikroTik команду ниже.

```routeros
/container shell [find where name="universal-vpn-core"] cmd="/bin/cat /tmp/uvpnc-setup-code"
```

Не передавайте одноразовый код другим. Введите его в локальной панели, задайте имя и отдельный пароль. При перезапуске до регистрации код изменится. На новом томе откроется мастер настройки, на настроенном — главная страница.

**Новый пароль** должен содержать от 8 до 16 символов, в том числе заглавную и строчную буквы и хотя бы одну цифру от 0 до 9. Можно использовать кириллицу. Старые пароли продолжат работать.

<a name="проверка"></a>

### Проверка результата и восстановление

- **401 Unauthorized** в старой вкладке может означать, что новая панель уже ждёт входа. Обновите вкладку и войдите. Новый обновлятор продолжит проверку сохранённого задания после входа. Пока задание выполняется, не запускайте установку повторно.
- **Ошибка реестра или проверки целостности.** Сверьте этап в **Компонентах**. Проверьте DNS и прямой доступ к Docker Hub по HTTPS. При необходимости скачайте отчёт диагностики. Оставьте проверку файлов включённой.
- **После переключения** сверьте **Панель 0.95b** и **Образ 0.95b**, настройки, счётчики, DNS и новое подключение. Одна лишь форма входа не подтверждает успех. Если запуск не подтвердится, система попытается вернуть прежний образ. Сохраните временную копию и питание до выяснения результата.

---

<a name="commands"></a>

## Installation commands / Команды установки

**Docker Hub**

```routeros
{ /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/v0.95b/version/0.95b/universal-vpn/install-dockerhub.rsc" dst-path="uvpn-hub-095b.rsc" check-certificate=yes; /import file-name="uvpn-hub-095b.rsc" }
```

**GitHub TAR**

```routeros
{ /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/v0.95b/version/0.95b/universal-vpn/install-latest.rsc" dst-path="uvpn-menu-095b.rsc" check-certificate=yes; /import file-name="uvpn-menu-095b.rsc" }
```
