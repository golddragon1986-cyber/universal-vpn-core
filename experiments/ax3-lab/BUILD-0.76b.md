# Сборка Universal VPN Core 0.76b на Linux

Это инструкция для сборки из исходников. Для установки готовых образов используйте [файлы выпуска v0.76b](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.76b). Для 0.76b нужна чистая установка. Сохраните резервную копию до перехода с прежней версии.

На выходе получаются четыре однослойных OCI TAR для RouterOS. Обычная и UPX-сборка для каждой архитектуры используют одну базу и одну пару исполняемых файлов. В каждом образе один Mihomo v1.19.35 с патчами проекта, статическая панель Rust с супервизором и пустой каталог конфигурации. Первоначальный маршрут — DIRECT.

| RouterOS | Alpine 3.25.1 | Rust 1.100.1 | Go 1.27.5 |
|---|---|---|---|
| arm | armv7 | armv7-unknown-linux-musleabihf | GOARCH=arm, GOARM=7 |
| arm64 | aarch64 | aarch64-unknown-linux-musl | GOARCH=arm64, GOARM64=v8.0 |

**Ограничение ARM64.** Для обоих вариантов ARM64 нужны страницы памяти 4 КиБ на целевой системе. Сборка с уплотнёнными модулями xtables несовместима с размером страницы 16 или 64 КиБ. В Linux размер можно проверить командой `getconf PAGESIZE` или по строке `KernelPageSize` в `/proc/self/smaps`. Ожидается 4096 байт.

## 1. Исходники

Потребуются Git, Python 3.12, curl, tar, sha256sum, rustup, Go 1.27.5, Zig 0.14.1 и UPX 5.3.1. Для тестов на хосте нужны также обычный компилятор C и системный линкер. Сверяйте контрольные суммы инструментов с данными поставщиков. Собирайте в чистом каталоге. Ниже команды для Bash в одном сеансе на хосте Linux.

```bash
set -euo pipefail
git clone --branch v0.76b --depth 1 https://github.com/golddragon1986-cyber/universal-vpn-core.git
cd universal-vpn-core
REPO="$PWD"
LAB="$REPO/experiments/ax3-lab"
REV=$(git rev-parse HEAD)
export SOURCE_DATE_EPOCH=$(git show -s --format=%ct HEAD)
WORK=$(mktemp -d)
printf 'Working directory %s\n' "$WORK"
mkdir -p "$WORK/input" "$WORK/core" "$WORK/tools"
```

Сохраните дерево репозитория целиком. Панель встраивает `vendor/panel/panel/vpn-flags.json`, а один из тестов читает `data/geodata-search.sqlite.gz`.

## 2. Mihomo

В архиве выпуска уже применены патчи проекта. Повторно накладывать их не требуется. Проверка `SHA256SUMS` внутри архива относится к исходникам, `BINARIES.sha256` — к паре несжатых бинарников.

```bash
cd "$WORK"
SRC=mihomo-v1.19.35-uvpnc-source.tar.gz
curl -fL --retry 3 "https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.76b/$SRC" -o "$SRC"
echo "7e13aa012b545361d51250dd4409d331e503b957536754699ac50135ac1f78c9  $SRC" | sha256sum -c -
tar -xzf "$SRC" --strip-components=1 -C "$WORK/core"
cd "$WORK/core"
sha256sum -c SHA256SUMS
sh build-uvpnc.sh
sha256sum -c BINARIES.sha256
```

Скрипт проверяет версию Go, запускает тесты патчей и `go mod verify`, затем собирает `mihomo-armv7` и `mihomo-arm64` с `CGO_ENABLED=0`, `with_gvisor`, `-mod=readonly`, `-trimpath` и `-buildvcs=false`. При расхождении хешей проверьте версию Go и сборочную среду до дальнейшей упаковки.

## 3. Панель и супервизор

C-зависимости проекта собираются для musl. В эталонной сборке использовался Zig 0.14.1. Обёртка ниже задаёт верную цель и удаляет второй аргумент `--target=`, который может добавить библиотека cc. Сам Rust использует rust-lld из `rust/.cargo/config.toml`.

```bash
cd "$LAB/rust"
rustup toolchain install 1.100.1 --profile minimal
rustup target add --toolchain 1.100.1 armv7-unknown-linux-musleabihf aarch64-unknown-linux-musl
test "$(zig version)" = 0.14.1
export CARGO_TARGET_DIR="$WORK/target"
cat > "$WORK/tools/armcc" <<'PY'
#!/usr/bin/env python3
import os, sys
target = (["arm-linux-musleabihf", "-mcpu=generic+v7a+vfp3d16"]
          if sys.argv[0].endswith("armv7cc") else ["aarch64-linux-musl"])
os.execvp("zig", ["zig", "cc", "-target", *target,
                  *(a for a in sys.argv[1:] if not a.startswith("--target="))])
PY
ln -s armcc "$WORK/tools/armv7cc"
printf '%s\n' '#!/bin/sh' 'exec zig ar "$@"' > "$WORK/tools/zigar"
chmod +x "$WORK/tools/armcc" "$WORK/tools/zigar"
export CC_armv7_unknown_linux_musleabihf="$WORK/tools/armv7cc"
export CC_aarch64_unknown_linux_musl="$WORK/tools/armcc"
export AR_armv7_unknown_linux_musleabihf="$WORK/tools/zigar"
export AR_aarch64_unknown_linux_musl="$WORK/tools/zigar"
cargo +1.100.1 fetch --locked
cargo +1.100.1 test --frozen
export CARGO_ENCODED_RUSTFLAGS=$(printf '%s\037%s\037%s\037%s\037%s' \
  '-C' 'target-feature=+crt-static' \
  "--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo" \
  "--remap-path-prefix=$PWD=/src" "--remap-path-prefix=$CARGO_TARGET_DIR=/target")
cargo +1.100.1 build --frozen --release \
  --target armv7-unknown-linux-musleabihf --target aarch64-unknown-linux-musl
cp "$CARGO_TARGET_DIR/armv7-unknown-linux-musleabihf/release/uvpnc-lab" "$WORK/input/uvpnc-lab-armv7"
cp "$CARGO_TARGET_DIR/aarch64-unknown-linux-musl/release/uvpnc-lab" "$WORK/input/uvpnc-lab-arm64"
```

## 4. Чистые файловые системы Alpine

Файл `packages_076.json` фиксирует 28 APK для ARMv7 и 31 для AArch64 вместе с SHA-256. Загрузите их один раз на хосте. Содержимое каталога APK можно сохранить для повторной автономной сборки. Если зеркало уже заменило пакет, используйте снимок репозитория с указанной версией. Скрипт отклонит несовпадающий файл.

```bash
cd "$LAB"
python3 rootfs_076.py armv7 "$WORK/cache" --fetch
python3 rootfs_076.py arm64 "$WORK/cache" --fetch
```

Для каждого варианта подготовьте **отдельную одноразовую машину Alpine 3.25.1** нужной архитектуры, например с помощью полносистемной эмуляции QEMU. Установите в ней `python3` и `openssl` через APK. Перенесите в каталог `/work` файлы `rootfs_076.py`, `packages_076.json`, `xtables_076.py` и каталог `cache` с подкаталогом соответствующей архитектуры. Используйте чистую систему с официальными ключами Alpine. На время создания базы сетевое подключение можно отключить.

Выполните в госте от root. Нужны права для chroot и создания устройства /dev/null в новом дереве. Каталог для временных файлов должен разрешать исполнение программ.

```sh
set -eu
cd /work
case "$(apk --print-arch)" in
  armv7)   ARCH=armv7 ;;
  aarch64) ARCH=arm64 ;;
  *) exit 1 ;;
esac
python3 rootfs_076.py "$ARCH" /work/cache --out "/work/base-$ARCH.tgz"
sha256sum "/work/base-$ARCH.tgz"
```

Скопируйте оба результата в `$WORK/input` на хосте. Имена — `base-armv7.tgz` и `base-arm64.tgz`. Сверьте хеши после переноса.

Система собирается через `apk --root --initdb` в пустом дереве. Скрипт проверяет SHA-256 локальных APK. Сам APK проверяет подписи. В реестре `world` остаются непосредственные зависимости образа. Пакеты Python, компиляторы и сборочные ключи из гостя в образ не переносятся. Скрипт выполняет установочные обработчики BusyBox, alpine-baselayout и ca-certificates, блокирует вход root с паролем и настраивает репозитории v3.25/main и v3.25/community.

На ARM64 сначала устанавливается штатный iptables 1.8.13-r0 в промежуточную систему. `xtables_076.py` обрабатывает 115 библиотек расширений. Он удаляет целые страницы нулевого заполнения между двумя сегментами PT_LOAD, пересчитывает смещения и проверяет адреса и байты секций. Затем `apk mkpkg` формирует локальный пакет с прежними зависимостями и обработчиком обновления. Подпись проверяется временным ключом. Для конечной системы выполняется отдельная установка с этим пакетом. При последующем обновлении iptables из официального репозитория возможен возврат к штатным размерам библиотек.

## 5. Четыре образа

Вернитесь в сеанс Bash на хосте. Укажите пустой путь для нового каталога результата. Упаковщику нужны подготовленные файлы и UPX 5.3.1 в PATH.

```bash
cd "$LAB"
python3 build_release_076.py "$WORK/input" "$WORK/core" "$(command -v upx)" "$WORK/images" --revision "$REV"
cd "$WORK/images"
sha256sum -c SHA256SUMS
```

Упаковщик проверяет статическую линковку, архитектуру ELF и маркеры исполняемых файлов через `stage_update.py`. Для вариантов UPX применяет `--best --lzma` к ядру и панели по отдельности. Для каждого файла выполняет `upx -t`, распаковку и побайтную сверку с оригиналом.

- `universal-vpn-core-armv7.tar` и `universal-vpn-core-armv7-upx.tar` для linux/arm/v7.
- `universal-vpn-core-arm64.tar` и `universal-vpn-core-arm64-upx.tar` для linux/arm64.
- `BUILD-INFO.json` и `SHA256SUMS` для контроля результата.

## 6. Проверка совместимости

Рецепт воспроизводит состав и параметры выпуска. На хеш TAR влияют путь компиляции, хост, временные метки, метаданные пакетов и сжатие слоя. Побайтное совпадение самостоятельной сборки с опубликованными образами не гарантируется. Сверяйте отдельно хеши бинарников, хеш TAR и идентификатор конфигурации OCI `image_id`. Последний соответствует digest конфигурации образа, значение SHA-256 всего TAR хранится отдельно.

Установщик RouterOS привязан к конкретным идентификаторам и размерам файлов выпуска. Для самостоятельной сборки с другими значениями создайте отдельный комплект скриптов с соответствующими проверками. Сохраните проверку идентификатора перед запуском. Сжатые TAR размещайте при установке на временном диске в ОЗУ.

Перед установкой на рабочее устройство запустите все четыре образа на изолированном стенде с /dev/net/tun, интерфейсом eth0 и тестовым шлюзом. Убедитесь, что в системе один процесс Mihomo, супервизор и панель, нет подписок, выбран DIRECT. Проверьте ответ API на порту 9091, версию ядра v1.19.35, правило для eth0 и маршрут по умолчанию через Meta в таблице 206. Отдельно проверьте iptables, nftables, расширения TCP и conntrack и поведение UPX после перезапуска.
