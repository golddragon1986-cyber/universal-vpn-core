# Сборка для RouterOS x86 и CHR

Сборщик `build_pc_09.py` использует OCI-метаданные, лицензии и исходники Mihomo из опубликованного выпуска 0.9b. Файловые системы создаются заново. Для нового комплекта нужен отдельный пустой каталог вывода. [Установка и проверка платформы](INSTALL-PC-0.9b.md).

## Подготовка

1. Создайте `$WORK/input` и `$WORK/base`. В `base` положите файлы из [выпуска 0.9b](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.9b) — `BUILD-INFO.json`, `universal-vpn-core-arm64.tar`, `LICENSE.mihomo`, `LICENSE.zstd`, `mihomo-v1.19.35-uvpnc-source.tar.gz` и `mihomo-meter-groups.patch`. Сборщик сверяет их с зафиксированным списком SHA-256. Образ ARM64 нужен только как источник структуры OCI и уведомлений о лицензиях.
2. Соберите панель компилятором Rust 1.100.1 из каталога `experiments/ax3-lab/rust` для `i686-unknown-linux-musl` и `x86_64-unknown-linux-musl`. Используйте статическую компоновку, `cargo build --release --locked --target <target>` и C-компилятор под ту же платформу для ring, sqlite и zstd. Файлы в `input` должны называться `uvpnc-lab-386` и `uvpnc-lab-amd64`.
3. Извлеките исходники Mihomo, проверьте `sha256sum -c SHA256SUMS`, затем примените `git apply mihomo-meter-groups.patch` из каталога исходников. Используйте Go 1.27.5, `CGO_ENABLED=0`, `GOOS=linux`, `GOARCH=386` или `GOARCH=amd64`. Для обоих вариантов возьмите команду `go build` и `ldflags` из `build-uvpnc.sh` архива, заменив целевую архитектуру, удалив GOARM и GOARM64. Выходные файлы в `input` — `mihomo-386` и `mihomo-amd64`.
4. Для каждой архитектуры в отдельном одноразовом госте Alpine 3.25.1 (`x86`, `x86_64`) создайте файловую систему. Используйте подписанные APK этой же ветки. Выполняйте следующие команды в чистом госте под root. Каталог `/img` должен быть пуст.

```sh
set -eu
mkdir /img
packages="alpine-baselayout alpine-keys alpine-release apk-tools busybox busybox-binsh ca-certificates iptables iptables-legacy musl-utils nftables ssl_client tzdata"
apk --keys-dir /etc/apk/keys --no-cache --repositories-file /etc/apk/repositories \
    --root /img --initdb add $packages
cp /etc/apk/repositories /img/etc/apk/repositories
chroot /img /sbin/apk --print-arch
tar -C /img -cf /tmp/fs.raw .
```

Скопируйте TAR из гостя в `input/x86/fs.raw` или `input/x86_64/fs.raw`. Не добавляйте настройки системы разработчика и пользовательские данные. Параметры контейнера и исполняемые файлы добавляет сборщик.

## Упаковка и проверка

Выполните из корня репозитория с UPX 5.3.1 и Python 3.12. Выходной каталог должен отсутствовать.

```sh
python3 experiments/ax3-lab/build_pc_09.py \
    --base "$WORK/base" --inputs "$WORK/input" --upx "$(command -v upx)" \
    --output "$WORK/pc" --revision "$(git rev-parse HEAD)"
python3 experiments/ax3-lab/test_pc_09.py "$WORK/pc"
python3 experiments/ax3-lab/veth/test_render.py
```

Проверка охватывает хеши, платформы OCI, классы ELF, файлы запуска, выделение отдельных пакетов для i686 и x86-64 и соответствие скриптов каждому TAR. При новой сборке используйте заново созданную четвёрку RSC. Идентификаторы зависят от файловой системы и ревизии.
