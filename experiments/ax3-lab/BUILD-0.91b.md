# Сборка панели и образов 0.91b

Для повторной сборки используйте исходники v0.91b. Нужны Python 3.11+, Rust с Linux musl для выбранных платформ, UPX 5.3.1 и Go 1.27.5. Для воспроизведения всего набора подготовьте четыре архитектуры.

1. В каталог `base` поместите четыре TAR, SHA256SUMS, LICENSE.zstd и BUILD-INFO.json из 0.9b. В каталог `pc` поместите четыре PC TAR, SHA256SUMS и BUILD-INFO.json из 0.91b. Этот набор заменяет промежуточную базу PC 0.9b, которая распространялась отдельно для тестирования. Для первой сборки использовалась база из [инструкции PC](BUILD-PC-0.9b.md).
2. В каталог `core` скачайте MIHOMO-BUILD-INFO.json и mihomo-1.19.36-uvpnc-source.zip выпуска 0.91b. Распакуйте копию ZIP в отдельный каталог. В нём выполните `sh rebuild.sh`. Деревья base и meter2 внутри ZIP уже содержат патчи. Для ARMv7 используется base. Поддержка исходящего Naive отключена.
3. Соберите панель из `experiments/ax3-lab/rust` командой `cargo build --release --locked --target <target>` для каждой архитектуры. Используйте статическую линковку musl и соответствующий компилятор C для зависимостей Rust. Цели для armv7, arm64, 386 и amd64 соответственно — armv7-unknown-linux-musleabihf, aarch64-unknown-linux-musl, i686-unknown-linux-musl и x86_64-unknown-linux-musl.
4. В `input` для каждой архитектуры ARCH нужны mihomo-ARCH и mihomo-ARCH.upx, uvpnc-lab-ARCH и uvpnc-lab-ARCH.upx. Скопируйте ядра из dist. Для сжатия панели используйте `upx --best --lzma -o uvpnc-lab-ARCH.upx uvpnc-lab-ARCH`. Проверьте происхождение входных файлов.

Из корня репозитория выполните команды для нового каталога результата.

```sh
python3 experiments/ax3-lab/build_release_091.py --base base --pc pc --mihomo core --inputs input --upx "$(command -v upx)" --revision "$(git rev-parse HEAD)" --output kit
python3 experiments/ax3-lab/veth/render.py kit --github
python3 experiments/ax3-lab/build_release_091.py --finalize --output kit
```

Сборщик сверяет SHA-256 исходных слоёв, исполняемых файлов, несжатого результата UPX и архива исходников ядра. Смена ревизии, компилятора или параметров упаковки может изменить хеши. Загрузчик с GitHub использует файлы конкретного опубликованного выпуска. Для своей сборки используйте соответствующий локальный комплект.

Проверка панели с готовыми TAR выполняется из каталога Rust через `UVPNC_TEST_091=/absolute/path/to/kit cargo test --locked`. Испытания совместимости описаны в [протоколе 0.91b](../../version/0.91b/universal-vpn/VALIDATION.md).
