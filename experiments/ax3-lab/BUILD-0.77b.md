# Сборка Universal VPN Core 0.77b

Сборщик выпускает четыре однослойных образа OCI для RouterOS. Он берёт **официальные TAR 0.76b** и заменяет в каждом панель с супервизором, файл `VERSION` и номер выпуска в `THIRD-PARTY-NOTICES.md`. Панель сообщает версию `0.77b`. Вариант образа указан в `VERSION` и метке OCI.

| Платформа | 0.77b | 0.77b-upx |
|---|---|---|
| linux/arm/v7 | `universal-vpn-core-armv7.tar` | `universal-vpn-core-armv7-upx.tar` |
| linux/arm64 | `universal-vpn-core-arm64.tar` | `universal-vpn-core-arm64-upx.tar` |

Alpine 3.25.1, Mihomo v1.19.35 с патчами проекта и остальные файлы сохраняются из соответствующего образа, включая уже сжатое ядро в вариантах UPX. Оба образа ARM64 требуют страниц памяти 4 КиБ. Для проверки исходников ядра и состава Alpine см. разделы 2 и 4 [рецепта 0.76b](BUILD-0.76b.md).

## Подготовка

Ниже приведены команды Bash для Linux с Python 3.12. Выполняйте их в одном сеансе из корня чистого репозитория. Сохраните исходные окончания строк LF, в том числе у встроенных файлов интерфейса. Для повторной сборки из тега `v0.77b` возьмите ревизию исходников и время из опубликованного `BUILD-INFO.json`. Финальный коммит с готовыми скриптами может отличаться от коммита исходников.

```bash
set -euo pipefail
REPO="$PWD"
LAB="$REPO/experiments/ax3-lab"
REL="$REPO/version/0.77b/universal-vpn"
WORK=$(mktemp -d)
mkdir -p "$WORK/base" "$WORK/input" "$WORK/tools"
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

Для нового выпуска до создания `BUILD-INFO.json` замените блок от `read` до `export` командами ниже. Заранее зафиксируйте исходники, шаблоны VETH и `$REL/CHANGELOG.md` в Git.

```bash
REV=$(git rev-parse HEAD)
export SOURCE_DATE_EPOCH=$(git show -s --format=%ct "$REV")
```

Скопируйте в `$WORK/base` перечисленные файлы выпуска 0.76b из локального архива или скачайте их один раз. Сама упаковка работает без сети.

```bash
url=https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.76b
for file in SHA256SUMS BUILD-INFO.json LICENSE.mihomo LICENSE.zstd \
            mihomo-v1.19.35-uvpnc-source.tar.gz universal-vpn-core-{armv7,arm64}{,-upx}.tar
do
  curl -fL --retry 3 "$url/$file" -o "$WORK/base/$file"
done
echo "eda9c08759eb933630adc99826cf80d4941ea8796d7a645d60791cb240b4d374  $WORK/base/SHA256SUMS" | sha256sum -c -
```

## Панели

Выберите один вариант подготовки.

**Из исходников или двух несжатых бинарников.** Выполните раздел 3 [рецепта 0.76b](BUILD-0.76b.md#3-панель-и-супервизор) на исходниках 0.77b с переменными выше. Потребуются Rust 1.100.1, Zig 0.14.1 и цели `armv7-unknown-linux-musleabihf`, `aarch64-unknown-linux-musl`. Готовые статические ELF можно сразу поместить в `$WORK/input` под именами `uvpnc-lab-armv7` и `uvpnc-lab-arm64`. Для этого варианта нужен UPX 5.3.1. Сборщик запустит `--best --lzma`, тест `-t` и побайтную сверку после распаковки.

```bash
UPX=$(command -v upx)
PACK=(--upx "$UPX")
```

**Из четырёх проверенных бинарников.** В `$WORK/input` должны лежать обе несжатые панели, `uvpnc-lab-armv7.upx`, `uvpnc-lab-arm64.upx` и доверенный `panels.json` из той же сборки. Каждый объект `armv7` и `arm64` содержит два поля SHA-256 в нижнем регистре, `panel_sha256` и `packed_panel_sha256`. Производитель должен проверить UPX 5.3.1 с теми же флагами, выполнить `upx -t` и сравнить распакованные файлы с оригиналами до записи хешей. В этом режиме сборщик сверяет хеши и заголовки ELF без запуска UPX.

```bash
PACK=()
```

## Упаковка и проверка

Для официального набора используйте `--github`. Этот флаг включает `install-latest.rsc`, привязанный к файлам тега `v0.77b`. Для собственной автономной сборки уберите `--github` и используйте четыре локальных скрипта из созданного комплекта. Укажите новый каталог результата.

```bash
cd "$REPO"
python3 "$LAB/veth/test_render.py"
python3 "$LAB/build_release_077.py" \
  --base "$WORK/base" --panels "$WORK/input" "${PACK[@]}" \
  --revision "$REV" --changelog "$REL/CHANGELOG.md" \
  --output "$WORK/release-0.77b" --github
(cd "$WORK/release-0.77b" && sha256sum -c SHA256SUMS)
```

Сборщик проверяет каждый использованный файл 0.76b по закреплённому списку SHA-256. После упаковки он заново читает образы, сверяет содержимое, права, владельцев, ссылки и метаданные OCI. `veth/render.py` создаёт скрипты по фактическим размерам, SHA-256 архивов и идентификаторам образов. Комплект также содержит README, список изменений, лицензии, исходники модифицированного Mihomo, `BUILD-INFO.json` и `SHA256SUMS`.

Для проверки совпадения с опубликованным выпуском выполните `(cd "$WORK/release-0.77b" && sha256sum -c "$REL/SHA256SUMS")`. Результат зависит от хоста компиляции, встроенных путей, времени, версий Python и zlib. При расхождении сравните хеши панелей в `BUILD-INFO.json`, затем `image_id` (SHA-256 конфигурации OCI) и `sha256` (SHA-256 всего TAR). Перед установкой проверьте все четыре варианта на изолированном стенде, включая запуск панели, версию ядра, маршрут DIRECT и работу VETH.
