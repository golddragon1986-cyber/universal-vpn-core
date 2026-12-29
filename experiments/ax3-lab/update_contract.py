"""Shared release contract for the builder and the offline RouterOS bridge."""
import json
from pathlib import Path
import re
from oci_layers import registry_row

CONTRACT = json.loads(Path(__file__).with_name("update-contract.json").read_bytes())
MIB = 1024 * 1024
MANIFEST_LIMIT = 128 * 1024


class ContractError(ValueError):
    """Stable build error code, failing field and a correction."""

    def __init__(self, code, field, action):
        self.code, self.field, self.action = code, field, action
        super().__init__(f"[{code}] {field} — {action}")


def require(condition, code, field, action):
    if not condition:
        raise ContractError(code, field, action)


def version_key(version):
    require(isinstance(version, str) and re.fullmatch(r"[0-9]{1,4}\.[0-9]{1,6}(?:b|rc)", version),
            "RELEASE_VERSION", "version", "Укажите номер выпуска в формате 0.94b или 0.95rc без префикса v.")
    a, b = version.removesuffix("rc").removesuffix("b").split(".")
    # For equal numeric versions the ordinary release follows its candidate.
    return int(a), int(b.ljust(6, "0")), int(version.endswith("b"))


def _unique(items):
    result = {}
    for k, v in items:
        require(k not in result, "RELEASE_JSON", k, "Уберите повторяющийся ключ в манифесте.")
        result[k] = v
    return result


def _reject_constant(_):
    raise ContractError("RELEASE_JSON", "BUILD-INFO.json", "Удалите NaN и бесконечные числа из JSON.")


def parse_manifest(raw, version):
    version_key(version)
    require(0 < len(raw) <= MANIFEST_LIMIT, "RELEASE_SIZE", "BUILD-INFO.json",
            "Уложите манифест в 128 КиБ, чтобы его прочитали установленные панели.")
    try:
        d = json.loads(raw.decode("utf-8"), object_pairs_hook=_unique, parse_constant=_reject_constant)
    except (UnicodeError, json.JSONDecodeError, RecursionError) as exc:
        raise ContractError("RELEASE_JSON", "BUILD-INFO.json", "Проверьте синтаксис JSON и UTF-8 без BOM.") from exc
    require(isinstance(d, dict) and d.get("version") == version, "RELEASE_VERSION", "BUILD-INFO.json",
            f"Сверьте номер выпуска с тегом v{version}.")
    require(d.get("clean_install_required") is False, "RELEASE_MIGRATION", "clean_install_required",
            "Подготовьте миграцию данных перед обновлением существующих установок.")
    if version in CONTRACT["historical"]:
        require("update" not in d, "RELEASE_HISTORY", "update",
                "Используйте исходный манифест опубликованного выпуска.")
    else:
        policy = d.get("update")
        require(isinstance(policy, dict), "RELEASE_CONTRACT", "update",
                "Сформируйте раздел update из update-contract.json.")
        for key in ("schema", "data", "health"):
            expected = CONTRACT["template"][key]
            require(type(policy.get(key)) is type(expected) and policy[key] == expected,
                    "RELEASE_CONTRACT", "update." + key,
                    f"Действующие панели ожидают {expected}. Для изменения формата нужна миграция.")
        require(type(policy.get("allow_downgrade")) is bool, "RELEASE_CONTRACT", "update.allow_downgrade",
                "Явно укажите true или false.")
        require("min_image_version" in d, "RELEASE_CONTRACT", "min_image_version",
                "Укажите минимальную совместимую версию образа.")
    if "min_image_version" in d:
        require(version_key("0.9b") <= version_key(d["min_image_version"]) <= version_key(version),
                "RELEASE_MIGRATION", "min_image_version", "Сверьте границы совместимости REDIRECT.")
    require(isinstance(d.get("images"), dict), "RELEASE_IMAGES", "images", "Добавьте таблицу образов.")
    return d


def manifest(version):
    version_key(version)
    path = Path(__file__).resolve().parents[2] / "version" / version / "universal-vpn/BUILD-INFO.json"
    return parse_manifest(path.read_bytes(), version)


def check_image(version, variant, image):
    suffix = "-upx" if variant.endswith("-upx") else ""
    platform = "linux/" + variant.removesuffix("-upx").replace("armv7", "arm/v7")
    label = "images." + variant
    require(isinstance(image, dict) and isinstance(image.get("sizes"), dict),
            "RELEASE_IMAGE", label, "Добавьте описание образа и размеры файлов.")
    sizes = image["sizes"]
    if "registry" in image:
        try:
            hub = registry_row(image)
            if hub is image:
                raise ValueError("Missing registry identity")
        except (TypeError,KeyError,ValueError) as exc:
            raise ContractError("RELEASE_OCI",label+".registry","Проверьте разные ID и SHA-256 обоих форматов.") from exc
        check_image(version,variant,hub)
    if "layers" in image:
        entries = image["layers"]
        require(isinstance(entries, list) and len(entries)==3 and "layer_sha256" not in image
                and all(isinstance(d, dict) and d.get("name")==key
                        and all(isinstance(d.get(f), str) and re.fullmatch("[0-9a-f]{64}",d[f]) for f in ("sha256","diff_id"))
                        and all(type(d.get(f)) is int and 0<d[f]<=104*MIB for f in ("bytes","blocks_4k"))
                        and d["blocks_4k"]%4096==0 for d,key in zip(entries,("base","core","panel")))
                and len({d["sha256"] for d in entries})==3
                and sum(d["blocks_4k"] for d in entries)==sizes.get("blocks_4k")
                and type(image.get("bytes")) is int and sum(d["bytes"] for d in entries)<image["bytes"],
                "RELEASE_OCI",label+".layers","Проверьте базу, ядро и панель, хеши и размеры слоёв.")
    require(image.get("platform") == platform and image.get("version") == version + suffix,
            "RELEASE_PLATFORM", label, f"Нужны {platform} и версия {version + suffix}.")
    for field in ("image_id", "sha256", "panel_sha256", "core_sha256") + (
            ("packed_panel_sha256", "packed_core_sha256") if suffix else ()):
        digest = image.get(field)
        require(isinstance(digest, str) and re.fullmatch("[0-9a-f]{64}", digest),
                "RELEASE_DIGEST", f"{label}.{field}", "Укажите SHA-256 соответствующего файла или образа.")
    for name, value, low, high in [
            ("bytes", image.get("bytes"), MIB, 48 * MIB),
            ("sizes.files", sizes.get("files"), MIB, 96 * MIB),
            ("sizes.blocks_4k", sizes.get("blocks_4k"), sizes.get("files"), 104 * MIB),
            ("sizes.panel", sizes.get("panel"), 4096, 160 * MIB),
            ("sizes.core", sizes.get("core"), 4096, 160 * MIB)]:
        require(type(value) is int and low <= value <= high, "RELEASE_SIZE", f"{label}.{name}",
                f"Проверьте размер в байтах. Панель допускает от {low} до {high}.")
    require(sizes["blocks_4k"] % 4096 == 0, "RELEASE_SIZE", f"{label}.sizes.blocks_4k",
            "Пересчитайте размер с округлением каждого файла до 4096 байт.")
