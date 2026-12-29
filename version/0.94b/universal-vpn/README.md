# 0.94b · Переходная панель для обновления до 0.95rc

Для **0.93b и 0.93b Fix 1** начните с панели. Устанавливать промежуточный контейнер не требуется.

1. Сохраните резервную копию настроек вне роутера. Убедитесь, что к роутеру есть отдельный доступ через WinBox.
2. Откройте **Компоненты → Проверить доступные версии**. В строке **Панель** выберите **0.94b** и нажмите **Обновить**.
3. После перезапуска панели перезагрузите страницу. Версия образа пока останется прежней.
4. Для перехода на предварительный выпуск откройте **Выбрать версию**, укажите **0.95rc** и нажмите **Проверить / обновить образ**. Дождитесь проверки места и резервной копии. При переключении образа VPN и панель кратко отключатся.
5. Если локальных пользователей ещё нет, создайте первого администратора после перехода на 0.95rc. [Инструкция для первого входа](https://github.com/golddragon1986-cyber/universal-vpn-core/blob/v0.95rc/experiments/ax3-lab/PANEL-ACCESS.md).

Эта версия нужна старым панелям, которые получают только GitHub Latest и умеют извлекать компоненты лишь из однослойного TAR. В GitHub Releases сохранены восемь таких архивов. В Docker Hub версия 0.94b содержит три слоя с теми же файлами. Выбирайте основной тег версии или вариант UPX для своей платформы. Для перехода с прежней схемы TUN сначала выполните [перенос данных](https://github.com/golddragon1986-cyber/universal-vpn-core/wiki/Upgrade).

## 0.94b · Upgrade bridge

Back up your settings off the router and keep WinBox available. On **0.93b or 0.93b Fix 1**, open **Components**, check for available versions and update **Panel** to **0.94b**. Reload the page. The container version stays unchanged. Select **0.95rc** explicitly under **Choose version**, then check and update the **container image**. The RC is opt-in. The intermediate container is optional.

GitHub TARs have one layer for legacy panel extraction. Docker Hub images have three layers with matching contents. The existing data volume is reused. Switching briefly interrupts VPN traffic. This route applies to the REDIRECT family. Older TUN installations need a separate migration.
