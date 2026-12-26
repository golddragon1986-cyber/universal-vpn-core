# Сборка и проверка Universal VPN Core 0.9b

Для разработки используйте исходники тега `v0.9b`. На роутере Python не требуется. Готовые файлы и инструкции для RouterOS находятся в [каталоге 0.9b](../../version/0.9b/universal-vpn/README.md).

## Подготовка

Выполняйте команды из корня репозитория. Подготовьте пустой каталог `$WORK` с подкаталогами `base` и `input`.

1. Поместите в `base` из [выпуска 0.83b](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/v0.83b) четыре TAR, `SHA256SUMS`, `BUILD-INFO.json`, `LICENSE.mihomo`, `LICENSE.zstd` и `mihomo-v1.19.35-uvpnc-source.tar.gz`. Сборщик проверит контрольную сумму исходного списка и хеш каждого используемого файла.
2. Соберите статическую панель для обеих архитектур из `experiments/ax3-lab/rust` по [рецепту сборки Rust](BUILD-0.76b.md#3-панель-и-супервизор). Положите в `input` файлы `uvpnc-lab-armv7` и `uvpnc-lab-arm64`. Ревизия исполняемых файлов указана в `source_commit` [метаданных образов](../../version/0.9b/universal-vpn/BUILD-INFO.json). Скрипты выпуска подготовлены отдельным коммитом.
3. Используйте [исходники и процедуру сборки Mihomo 0.83b](BUILD-0.83b.md#mihomo-v11935) с Go 1.27.5. Для ARMv7 используется исходная сборка. Для ARM64 перед компиляцией дополнительно примените `patches/mihomo-meter-groups.patch` в корне распакованных исходников. Сверяйте результат ARM64 с `core_sha256` из метаданных 0.9b. Для повторной упаковки можно взять `/mihomo` из соответствующего несжатого образа. Положите проверенные `mihomo-armv7` и `mihomo-arm64` в `input`. Профилировщик, TProxy и экспериментальный патч sing-tun в сборку не входят.
4. Поместите в `input` файл [iptables-armv7-tools.tar](https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.9b/iptables-armv7-tools.tar). Это набор библиотек и xtables для сборщика. Не импортируйте его как контейнер. Используйте UPX 5.3.1.

## Упаковка

```bash
export SOURCE_DATE_EPOCH=1798284376
python3 experiments/ax3-lab/build_release_09.py \
  --base "$WORK/base" --panels "$WORK/input" \
  --legacy "$WORK/input/iptables-armv7-tools.tar" --upx "$(command -v upx)" \
  --revision 1956f5f70b64837d3283d46541d49a6b321bb7f5 --output "$WORK/release-0.9b"
python3 scripts/upgrade09/verify_kit.py "$WORK/release-0.9b"
python3 scripts/upgrade09/test_upgrade.py
python3 experiments/ax3-lab/veth/test_render.py
```

Для изменённой панели укажите свою ревизию. Сборщик проверяет хеши двух версий ядра, архитектуру ELF, распаковку UPX, структуру слоёв OCI и соответствие старых и новых идентификаторов. Собственная пересборка может иметь другие хеши. Используйте RSC вместе с образами, для которых они сгенерированы. Загрузчик GitHub предназначен для опубликованных файлов тега.
