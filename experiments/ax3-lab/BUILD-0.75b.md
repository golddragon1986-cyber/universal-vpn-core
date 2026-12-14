# Сборка Universal VPN Core 0.75b

Исходники панели и супервизора находятся в `rust/src`. Систему собирали с Rust 1.90.0, Go 1.26.11 и UPX 5.3.1. Python нужен только на машине сборки. Для установки готовых образов см. [руководство](../../version/0.75b/universal-vpn/README.md).

1. Скачайте из [0.72b](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.72b) стандартные `universal-vpn-core-arm64.tar` и `universal-vpn-core-armv7.tar` в отдельную папку `BASE`. Упаковщик использует только файлы проверенной базы и исключает прежнюю панель, Python и пользовательские данные.
2. Распакуйте [исходники Mihomo](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.75b/mihomo-v1.19.35-uvpnc-source.tar.gz) в `CORE`. В этом каталоге выполните `sh build-uvpnc.sh` и `sha256sum -c BINARIES.sha256`. Лицензия и порядок применения патчей находятся в архиве. Патчи уже применены.
3. Подготовьте Rust с целями `armv7-unknown-linux-musleabihf` и `aarch64-unknown-linux-musl`. Для C-зависимостей укажите в переменных `CC_<target>` и `AR_<target>` кросс-компилятор musl и архиватор для соответствующей архитектуры. В имени переменной замените дефисы цели на подчёркивания. Для ARMv7 используется hard-float ABI. Выполните в каталоге `experiments/ax3-lab/rust` следующие команды.

```sh
cargo test --locked
export RUSTFLAGS="-C target-feature=+crt-static --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo --remap-path-prefix=$PWD=/src"
cargo build --locked --release --target armv7-unknown-linux-musleabihf
cargo build --locked --release --target aarch64-unknown-linux-musl
```

4. Перейдите в `experiments/ax3-lab`. Задайте абсолютные пути в переменных `BASE`, `CORE`, `UPX` (исполняемый файл) и `OUT` (новый каталог). Упаковщик проверяет SHA-256 базы, патченного ядра и панели для каждой цели. В режиме UPX он проверяет возврат к исходным байтам обоих бинарников.

```sh
python3 build_release_075.py "$BASE" "$CORE" "$CORE/LICENSE" "$UPX" "$OUT"
```

Результат включает четыре OCI TAR и `BUILD-INFO.json`. Поле `source_commit` указывает на ревизию исходников панели до добавления установщиков и описания. Идентификаторы OCI в `01-install.rsc` привязаны к опубликованным TAR. Другая версия компилятора, путь или ОС сборки могут изменить SHA-256. Для самостоятельной сборки с отличающимися бинарниками проверьте происхождение файлов и создайте отдельный набор контрольных сумм и соответствующий установщик. Не подменяйте файлы официального выпуска.
