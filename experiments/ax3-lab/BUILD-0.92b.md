# Повторная сборка Universal VPN Core 0.92b

Для повторения нужна рабочая копия исходников выпуска с окончаниями строк LF, Python 3.11+, Rust 1.100.1 с Linux musl, компилятор C для зависимостей Rust, Go 1.27.5 и UPX 5.3.1. Сборку выполняйте вне роутера.

1. В каталог `base` скачайте из [0.91b](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.91b) восемь TAR, `BUILD-INFO.json`, `SHA256SUMS`, `LICENSE.zstd`, `LICENSE.mihomo`, `MIHOMO-BUILD-INFO.json` и `mihomo-1.19.36-uvpnc-source.zip`. У двух выпусков имя архива исходников совпадает. Содержимое и контрольные суммы различаются.
2. Отдельно распакуйте [исходники Mihomo из 0.92b](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.92b/mihomo-1.19.36-uvpnc-source.zip). Выполните `sh rebuild.sh`. В архив включены деревья с патчами, параметры Go и контрольные суммы бинарных файлов. ARMv7 использует дерево base, остальные платформы используют meter2. Скопируйте восемь файлов из dist в каталог `input`.
3. В `experiments/ax3-lab/rust` задайте переменную окружения `CARGO_PROFILE_RELEASE_OPT_LEVEL=z` и выполните `cargo build --release --locked --target TARGET` для каждой архитектуры. Используйте статическую линковку musl. В эталонной сборке пути исходников, кеша Cargo и каталога результатов заменены при компиляции на `/src`, `/cargo` и `/target`.
4. Скопируйте программы в `input/uvpnc-lab-ARCH`. Для каждой соберите `upx --best --lzma -o input/uvpnc-lab-ARCH.upx input/uvpnc-lab-ARCH`. В итоге в input должно быть 16 программ.

| ARCH | TARGET |
|---|---|
| armv7 | armv7-unknown-linux-musleabihf |
| arm64 | aarch64-unknown-linux-musl |
| 386 | i686-unknown-linux-musl |
| amd64 | x86_64-unknown-linux-musl |

Из корня репозитория укажите коммит сборки и время из манифеста. Воспроизведение точного хеша зависит от компилятора, окружения, версий Python и zlib и параметров упаковки.

```sh
export SOURCE_DATE_EPOCH=1798445398
python3 experiments/ax3-lab/build_release_092.py --base base --inputs input --upx "$(command -v upx)" --revision 7735fcb39d13680cec51dff7e0ee5e067945b853 --output kit
python3 experiments/ax3-lab/veth/render.py kit --github
(cd kit && sha256sum -c SHA256SUMS)
```

Сборщик сверяет базовый выпуск, ABI, типы ELF, обратную распаковку UPX, все файлы слоя и метаданные OCI. Передавайте ему только программы, происхождение которых проверили. Сгенерированное онлайн-меню привязано к официальным файлам на GitHub. Оно не раздаёт локальные TAR.
