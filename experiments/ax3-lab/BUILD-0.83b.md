# Сборка Universal VPN Core 0.83b

Сборщик выпускает четыре однослойных образа OCI для RouterOS. Он берёт проверенную файловую систему Alpine 3.25.1 из соответствующего образа 0.77b и заменяет панель с супервизором, Mihomo, файл `VERSION` и номер выпуска в уведомлениях о сторонних компонентах. Для ARM64 нужны страницы памяти 4 КиБ. В каждом образе один исполняемый файл Mihomo и ссылка на него.

| Платформа | Обычная сборка | Панель и ядро с UPX |
|---|---|---|
| linux/arm/v7 | `universal-vpn-core-armv7.tar` | `universal-vpn-core-armv7-upx.tar` |
| linux/arm64 | `universal-vpn-core-arm64.tar` | `universal-vpn-core-arm64-upx.tar` |

## Подготовка

Выполняйте команды в одной сессии Bash на Linux из чистого репозитория тега `v0.83b`. Сохраните окончания строк LF. Понадобятся Python 3.12, Git, curl, tar, sha256sum, Go 1.27.5, Rust 1.100.1, Zig 0.14.1 и UPX 5.3.1. Для тестов Rust на хосте нужны компилятор C и системный линкер. Загрузите зависимости и инструменты заранее, если собираете без сети.

```bash
set -euo pipefail
REPO="$PWD"
LAB="$REPO/experiments/ax3-lab"
REL="$REPO/version/0.83b/universal-vpn"
WORK=$(mktemp -d)
mkdir -p "$WORK"/{base,input,core,tools}
printf 'Working directory %s\n' "$WORK"
read -r REV SOURCE_DATE_EPOCH < <(python3 - "$REL/BUILD-INFO.json" <<'PY'
from datetime import datetime
import json, sys
with open(sys.argv[1], encoding="utf-8") as f:
    info = json.load(f)
print(info["source_commit"], int(datetime.fromisoformat(info["created"]).timestamp()))
PY
)
export SOURCE_DATE_EPOCH
```

Коммит с готовыми установщиками может отличаться от ревизии исходников. При подготовке нового выпуска до создания `BUILD-INFO.json` замените блок от `read` до `export` командами ниже. В Git должны быть зафиксированы исходники, шаблоны VETH и список изменений.

```bash
REV=$(git rev-parse HEAD)
export SOURCE_DATE_EPOCH=$(git show -s --format=%ct "$REV")
```

## Базовые образы

Скачайте файлы 0.77b или скопируйте их из проверенного локального архива в `$WORK/base`. Для проверки состава Alpine используйте [описание сборки 0.76b](BUILD-0.76b.md#4-чистые-файловые-системы-alpine).

```bash
url=https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download
for file in SHA256SUMS BUILD-INFO.json LICENSE.mihomo LICENSE.zstd \
            universal-vpn-core-{armv7,arm64}{,-upx}.tar
do
  curl -fL --retry 3 "$url/v0.77b/$file" -o "$WORK/base/$file"
done
echo "53e17d96b479f3e46c60fc3e2e15656f2cb9bafc544baf1abcda215de6f86b69  $WORK/base/SHA256SUMS" | sha256sum -c -
```

## Mihomo v1.19.35

Возьмите архив исходников **из выпуска 0.83b**. В нём уже применены семь патчей, включая DNS персональных сценариев, накопительный учёт TCP и UDP, трассировку и запись пути активных соединений. Порядок указан в `patches/ORDER.txt` внутри архива. Сам архив тоже нужен для упаковки.

```bash
SRC=mihomo-v1.19.35-uvpnc-source.tar.gz
cd "$WORK/input"
curl -fL --retry 3 "$url/v0.83b/$SRC" -o "$SRC"
grep -F "  $SRC" "$REL/SHA256SUMS" | sha256sum -c -
tar -xzf "$SRC" --strip-components=1 -C "$WORK/core"
cd "$WORK/core"
sha256sum -c SHA256SUMS
test "$(go env GOVERSION)" = go1.27.5
sh build-uvpnc.sh
sha256sum -c BINARIES.sha256
cp mihomo-armv7 mihomo-arm64 "$WORK/input/"
```

Здесь `SHA256SUMS` внутри архива фиксирует исходники, а `BINARIES.sha256` содержит хеши двух несжатых ELF. Если подготавливаете выпуск впервые, положите проверенный архив и соответствующие ему бинарники в `$WORK/input` напрямую. Артефакты должны соответствовать одной сборке.

## Панель и супервизор

Выполните [раздел 3 рецепта 0.76b](BUILD-0.76b.md#3-панель-и-супервизор) на исходниках 0.83b с переменными из раздела подготовки. Цели компиляции — `armv7-unknown-linux-musleabihf` и `aarch64-unknown-linux-musl`. Статические бинарники должны оказаться в `$WORK/input` под именами `uvpnc-lab-armv7` и `uvpnc-lab-arm64`.

## Упаковка

Сборщик работает без сети. Флаг `--github` добавляет скрипт подготовки панели для 0.8b, 0.81b и 0.82b и загрузчик `install-latest.rsc`, привязанный к файлам тега `v0.83b`. Для самостоятельной локальной сборки опустите этот флаг и используйте четыре локальных скрипта. Укажите новый каталог результата.

```bash
cd "$REPO"
python3 "$LAB/veth/test_render.py"
python3 "$LAB/build_release_08.py" \
  --base "$WORK/base" --panels "$WORK/input" --upx "$(command -v upx)" \
  --revision "$REV" --changelog "$REL/CHANGELOG.md" \
  --output "$WORK/release-0.83b" --github
(cd "$WORK/release-0.83b" && sha256sum -c SHA256SUMS)
```

Для обоих исполняемых файлов сборщик проверяет архитектуру и статическую компоновку, затем вызывает UPX с флагами `--best --lzma`, запускает `upx -t` и сверяет распакованную копию с оригиналом побайтно. Для обычных образов используются исходные ELF. Все четыре результата повторно открываются для проверки дескрипторов OCI, команд запуска, путей, прав доступа, ссылок, владельцев и контрольных сумм. Скрипты RouterOS генерируются по окончательным размерам TAR, хешам и идентификаторам образов.

Сравните полученный комплект с опубликованным командой `(cd "$WORK/release-0.83b" && sha256sum -c "$REL/SHA256SUMS")`. Результат может зависеть от хоста компиляции, встроенных путей, версий Python и zlib. При расхождении сравните хеши панелей и ядра в `BUILD-INFO.json`, затем `image_id` и `sha256` образа. Перед установкой проверьте каждую сборку на изолированном стенде с пустым томом, включая запуск, доступ к панели и VETH, работу DIRECT, персональных правил, раздельного DNS и диагностики.
