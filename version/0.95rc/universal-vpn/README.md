# Universal VPN Core 0.95rc

**Предварительный выпуск для RouterOS.** Четыре платформы, Full и UPX. ARMv7 и ARM64 — основные. x86 и x86-64 — экспериментальные. Теги Docker Hub `latest` и `upx` остаются на 0.93b.

## Обновление 0.93b и 0.93b Fix 1

1. Сохраните резервную копию настроек вне роутера. Оставьте доступ к RouterOS через WinBox или SSH.
2. В **Компонентах** проверьте доступные версии. Обновите только **Панель** до [0.94b](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.94b). Перезагрузите страницу. На этом этапе образ остаётся 0.93b.
3. Нажмите **Выбрать версию**, укажите **0.95rc** и проверьте выбранный выпуск. Нажмите **Проверить / обновить образ**. По умолчанию используется Docker Hub. Если реестр недоступен и на диске есть место для второго образа, можно выбрать GitHub TAR.
4. После проверки места подтвердите замену. При переключении образа панель и VPN кратко отключатся. Не отключайте питание. Том данных с настройками и статистикой сохраняется. Если проверка запуска не пройдёт, установщик попытается вернуть прежний образ. До переустановки проверьте отчёт диагностики.
5. Если локальных пользователей ещё нет, создайте первого администратора панели по одноразовому коду из терминала RouterOS. Пароль RouterOS для входа в панель не используется. При обновлении существующего тома мастер первой настройки не запускается.

Для установленной панели 0.94b начинайте с шага 3. Промежуточный контейнер 0.94b устанавливать не требуется. Для старых версий с TUN используйте [отдельный порядок миграции](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Upgrade).

## Что изменилось

- Образ разделён на базовую систему, Mihomo и панель. При обновлении через реестр RouterOS может использовать уже сохранённые слои. При первом переходе с однослойного образа потребуется загрузить все три слоя.
- Добавлены локальные пользователи, режим чтения и просмотр доступных сведений о своём устройстве без входа. На чистом томе мастер собирает общий черновик. Завершение отправляет одно задание.
- Правила, маршруты и DNS учитывают выбранного клиента. Появились участники ручных правил и порядок локальных DNS-групп относительно RouterOS. Уточнены привязки GeoDAT.
- Подписки используют Happ + HWID. Сохраняется идентификатор установки. Обновлено ядро Mihomo v1.19.36 с патчами совместимости импорта и учёта трафика.
- В диагностике доступны проверка скорости с клиента и с роутера, пределы трафика и времени, общая история десяти запусков. Добавлены проверка и восстановление управляемых правил RouterOS, отчёт об ошибках и очистка установочных файлов с предварительным просмотром.

## Чистая установка

Используйте **одну** команду на роутере с поддержкой контейнеров. Команды привязаны к версии 0.95rc. Для обновления используйте шаги выше.

**Docker Hub**

```routeros
{ /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/v0.95rc/version/0.95rc/universal-vpn/install-dockerhub.rsc" dst-path="uvpn-hub-095rc.rsc" check-certificate=yes; /import file-name="uvpn-hub-095rc.rsc" }
```

**GitHub TAR**

```routeros
{ /tool fetch url="https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/v0.95rc/version/0.95rc/universal-vpn/install-latest.rsc" dst-path="uvpn-menu-095rc.rsc" check-certificate=yes; /import file-name="uvpn-menu-095rc.rsc" }
```

**Одноразовый код первого администратора** для штатного контейнера

```routeros
/container shell [find where name="universal-vpn-core"] cmd="/bin/cat /tmp/uvpnc-setup-code"
```

[Первый вход и права пользователей](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.95rc/experiments/ax3-lab/PANEL-ACCESS.md) · [Обновление и откат](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.95rc/experiments/ax3-lab/VERSION-MANAGER.md) · [Docker Hub](https://hub.docker.com/r/golddragon86/universal-vpn-core/tags)

## English

**0.95rc is opt-in.** Back up your settings off the router and keep WinBox or SSH available. On 0.93b or 0.93b Fix 1, check for updates in **Components** and update **Panel** to **0.94b**. Reload the page. Select **0.95rc** explicitly, then check and update the **container image**. Skip the intermediate container. Allow a brief VPN interruption and keep power connected until the health check finishes. The data volume is reused. On startup failure the updater attempts rollback.

For new installations use one of the pinned commands above. On first sign-in create a local administrator with the one-time code shown by the last command. Existing data volumes skip Quick Setup. This release adds separate base, Mihomo and panel layers, local access roles, client-specific rules and DNS, import compatibility fixes, RouterOS recovery, disk cleanup and speed tests. ARMv7 and ARM64 are the primary platforms. x86 and AMD64 are experimental. Docker Hub tags `0.95rc` and `0.95rc-upx` include all four architectures.
