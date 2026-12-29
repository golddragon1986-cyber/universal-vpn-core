"""Check a local REDIRECT release before publication, without network or execution."""
import argparse
import io
import json
from pathlib import Path
import re
import tarfile
import zlib

from build_release_091 import ABI, REDIRECT_ABI, IMAGES
from build_release_08 import regular, sums
from build_veth_preview import PANEL, STAMP, sha, unpack
from update_contract import ContractError, MANIFEST_LIMIT, MIB, check_image, parse_manifest, require, version_key
from veth.render import render
from oci_layers import registry_row


def check_stream(stream, row, name, version, variant):
    """0.93b deserializes even optional stream metadata before choosing disk mode."""
    def valid_digest(field):
        value = stream.get(field)
        return isinstance(value, str) and re.fullmatch(r"[a-f0-9]{64}", value)

    require(isinstance(stream, dict)
            and all(valid_digest(k) for k in ("seed", "helper", "source", "old_layer"))
            and stream["source"] != row["image_id"] and stream.get("target") == row["image_id"]
            and stream.get("platform") == variant and stream.get("build") == version
            and stream.get("panel_ack") is True
            and stream["seed"] not in (stream["helper"], row["image_id"])
            and type(stream.get("blocks")) is int and stream["blocks"] == row["sizes"]["blocks_4k"]
            and type(stream.get("old_blocks")) is int and stream["old_blocks"] % 4096 == 0
            and stream["blocks"] + 65536 <= stream["old_blocks"] <= 104 * MIB,
            "RELEASE_STREAM", name + ".stream",
            "Пересоберите потоковый комплект для этой пары образов или уберите необязательное поле stream.")


def check_catalog(doc):
    """Keep the original supervisor ABI visible to the 0.9b catalog."""
    version = doc["version"]
    for field, expected in (("component_abi", ABI), ("redirect_abi", REDIRECT_ABI),
                            ("component_updates", True), ("min_image_version", "0.9b"),
                            ("arm64_page_kib", 4)):
        value = doc.get(field)
        require(type(value) is type(expected) and value == expected, "RELEASE_ABI", field,
                f"Для обновления с 0.9b–0.93b требуется {expected}. Иначе нужен отдельный путь миграции.")
    require(isinstance(doc.get("mihomo"), str) and re.fullmatch(r"v[0-9]{1,6}\.[0-9]{1,6}\.[0-9]{1,6}", doc["mihomo"]),
            "RELEASE_VERSION", "mihomo", "Укажите версию ядра в формате v1.19.36.")
    rows = doc["images"]
    diff = rows.keys() ^ IMAGES.keys()
    require(not diff, "RELEASE_IMAGES", ", ".join(sorted(diff)),
            "Сверьте имена и состав восьми архивов Full и UPX для ARMv7, ARM64, 386 и amd64.")
    ids = set()
    require(len({"registry" in row for row in rows.values()})==1,"RELEASE_OCI","images",
            "Подготовьте единый набор вариантов GitHub и Docker Hub.")
    for name, (arch, suffix) in IMAGES.items():
        row = rows[name]
        check_image(version, arch + suffix, row)
        if row.get("stream") is not None:
            check_stream(row["stream"], row, name, version, arch + suffix)
        require(row["image_id"] not in ids, "RELEASE_IMAGE_ID", name, "Пересоберите дублирующийся образ.")
        ids.add(row["image_id"])
        if "registry" in row:
            hub_id=registry_row(row)["image_id"]
            require(hub_id not in ids, "RELEASE_IMAGE_ID",name+".registry","Проверьте ID образов в реестре.")
            ids.add(hub_id)
        if suffix:
            full = rows[f"universal-vpn-core-{arch}.tar"]
            for field in ("panel_sha256", "core_sha256"):
                require(row[field] == full[field], "RELEASE_UPX", f"{name}.{field}",
                        "Сверьте хеш исходного файла с парным образом Full.")
    try:
        return render(doc, version)
    except ValueError as exc:
        raise ContractError("RELEASE_INSTALLER", "veth/render.py",
                            f"Устраните ошибку генератора установщика ({exc}).") from exc


def check_payload(data, row, name, doc):
    """Use the same OCI identity checks as the builder, then verify the installed bytes."""
    try:
        _, _, manifest, config, raw = unpack(data, row)
        require(config["config"]["Labels"]["org.opencontainers.image.revision"] == doc["source_commit"],
                "RELEASE_OCI", name, "Сверьте слой OCI и ревизию исходников.")
        arch, suffix = IMAGES[name]
        prefix = "packed_" if suffix else ""
        files, blocks, seen = 0, 0, set()
        with tarfile.open(fileobj=io.BytesIO(raw), mode="r:") as layer:
            for member in layer:
                if member.isfile():
                    files += member.size
                    blocks += (member.size + 4095) // 4096 * 4096
                if member.name not in (PANEL, "mihomo", STAMP):
                    continue
                require(member.name not in seen and member.isfile(), "RELEASE_OCI",
                        f"{name}/{member.name}", "Уберите дубликат или ссылку в слое OCI.")
                seen.add(member.name)
                content = layer.extractfile(member).read()
                if member.name == STAMP:
                    require(content == (row["version"] + "\n").encode(), "RELEASE_VERSION", name,
                            "Исправьте версию в файле VERSION внутри образа.")
                    continue
                kind = "panel" if member.name == PANEL else "core"
                require(member.mode & 0o111 and len(content) == row["sizes"][kind]
                        and sha(content) == row[prefix + kind + "_sha256"],
                        "RELEASE_COMPONENT", f"{name}/{member.name}",
                        "Сверьте право запуска, размер и SHA-256 компонента с манифестом.")
                elf_class, elf_machine = {"armv7": (1, 40), "arm64": (2, 183),
                                          "386": (1, 3), "amd64": (2, 62)}[arch]
                require(content[:7] == b"\x7fELF" + bytes([elf_class, 1, 1])
                        and int.from_bytes(content[18:20], "little") == elf_machine
                        and (b"UPX!" in content[:4096]) == bool(suffix),
                        "RELEASE_ELF", f"{name}/{member.name}",
                        "Подберите исполняемый файл для этой платформы и варианта Full или UPX.")
                if not suffix:
                    markers = [b"uvpnc-accounting-dns-v1"]
                    if kind == "panel":
                        markers = [doc["version"].encode(), REDIRECT_ABI.encode(), b"native-redirect-abi"]
                        if version_key(doc["version"]) >= version_key("0.92b"):
                            markers.append(b"UVPNC-RAM-1")
                        if version_key(doc["version"]) >= version_key("0.93b"):
                            markers += [b"native-image-probe", b"uvpn-upgrade/state.txt"]
                    for marker in markers:
                        require(marker in content, "RELEASE_PROTOCOL", f"{name}/{member.name}",
                                f"Проверьте поддержку требуемого протокола или версии {marker.decode()}.")
        require(seen == {PANEL, "mihomo", STAMP}, "RELEASE_OCI", name,
                "Добавьте панель, ядро и VERSION в корневой слой.")
        require((files, blocks) == (row["sizes"]["files"], row["sizes"]["blocks_4k"]),
                "RELEASE_SIZE", name, "Пересчитайте фактическую распаковку и дисковые блоки.")
        return manifest
    except ContractError:
        raise
    except (OSError, EOFError, KeyError, TypeError, IndexError, ValueError, tarfile.TarError, zlib.error) as exc:
        raise ContractError("RELEASE_OCI", name, "Проверьте структуру, порядок слоёв, хеши и платформу OCI.") from exc


def check_github(meta, version, expected):
    tag = "v" + version
    require(isinstance(meta, dict) and meta.get("tag_name") == tag and meta.get("draft") is False
            and (meta.get("prerelease") is False or version.endswith("rc") and meta.get("prerelease") is True)
            and isinstance(meta.get("assets"), list),
            "RELEASE_GITHUB", tag, "Проверьте тег и статус публичного стабильного выпуска.")
    for name, (size, digest) in expected.items():
        rows = [r for r in meta["assets"] if isinstance(r, dict) and r.get("name") == name]
        require(len(rows) == 1, "RELEASE_GITHUB", name, "В выпуске должен быть ровно один файл с этим именем.")
        row = rows[0]
        url = f"https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/{tag}/{name}"
        for field, want in (("state", "uploaded"), ("browser_download_url", url), ("size", size),
                            ("digest", "sha256:" + digest)):
            require(type(row.get(field)) is type(want) and row[field] == want, "RELEASE_GITHUB",
                    f"{name}.{field}", "Сверьте файл на GitHub с локальным комплектом и дождитесь обработки.")
        require(type(row.get("id")) is int and 0 < row["id"] < 2**63, "RELEASE_GITHUB", f"{name}.id",
                "Проверьте идентификатор файла для загрузки через RouterOS Fetch.")


def check_docker(path, expected):
    """Verify all per-platform registry descriptors against the registry kit."""
    try:
        require(path.stat().st_size <= MANIFEST_LIMIT, "RELEASE_SIZE", path.name,
                "Сократите манифест тега до 128 КиБ.")
        actual = json.loads(regular(path))
    except ContractError:
        raise
    except (OSError, ValueError) as exc:
        raise ContractError("RELEASE_DOCKER", path.name,
                            "Сохраните ответ реестра для этого тега в формате JSON.") from exc
    require(isinstance(actual, dict) and isinstance(actual.get("config"), dict)
            and actual["config"].get("digest") == expected["config"]["digest"]
            and isinstance(actual.get("layers"), list) and len(actual["layers"]) == len(expected["layers"])
            and all(isinstance(d, dict) and all(d.get(k) == ref[k] for k in ("digest", "size"))
                    for d, ref in zip(actual["layers"],expected["layers"])),
            "RELEASE_DOCKER", path.name,
            "Сверьте порядок и хеши слоёв и идентификатор образа с OCI из комплекта.")


def verify_kit(folder, version, *, installers=True, github=None, docker=None):
    """Run on a trusted local build directory. Never rewrite hashes or scripts."""
    def read(name):
        try:
            return regular(folder / name)
        except (ValueError, OSError) as exc:
            raise ContractError("RELEASE_FILE", name, "Верните обычный читаемый файл в каталог выпуска.") from exc

    raw = read("BUILD-INFO.json")
    doc = parse_manifest(raw, version)
    scripts = check_catalog(doc)
    try:
        pinned = sums(read("SHA256SUMS"))
    except ContractError:
        raise
    except ValueError as exc:
        raise ContractError("RELEASE_SUMS", "SHA256SUMS", "Исправьте формат или дубликаты контрольных сумм.") from exc
    expected = {}

    def record(name, data):
        digest = sha(data)
        require(pinned.get(name) == digest, "RELEASE_SUMS", name,
                "Сверьте исходную сборку и SHA256SUMS. Не перепривязывайте хеши изменённых файлов.")
        expected[name] = len(data), digest

    record("BUILD-INFO.json", raw)
    if installers:
        for name, wanted in scripts.items():
            body = read(name)
            require(body == wanted, "RELEASE_INSTALLER", name,
                    "Сгенерируйте скрипты veth/render.py --github по манифесту этого выпуска.")
            record(name, body)
    for name in IMAGES:
        row = doc["images"][name]
        body = read(name)
        record(name, body)
        require(expected[name] == (row["bytes"], row["sha256"]), "RELEASE_TAR", name,
                "Сверьте размер и SHA-256 архива с BUILD-INFO.json.")
        oci = check_payload(body, row, name, doc)
        if "registry" in row:
            hub=registry_row(row)
            reg=read("registry/"+name)
            require(len(reg)==hub["bytes"] and sha(reg)==hub["sha256"],
                    "RELEASE_DOCKER", name, "Пересоберите трёхслойный вариант из того же комплекта.")
            oci=check_payload(reg,hub,name,doc)
            gh_cfg, gh_root=unpack(body,row)[-2:]
            hub_cfg, hub_root=unpack(reg,hub)[-2:]
            require(gh_cfg["config"]==hub_cfg["config"] and gh_root==hub_root,
                    "RELEASE_DOCKER", name, "Сверьте содержимое rootfs и настройки обоих форматов.")
        if docker is not None:
            arch, suffix = IMAGES[name]
            check_docker(docker / f"{version}-{arch}{suffix}.json", oci)
    if github is not None:
        check_github(github, version, expected)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("folder", type=Path)
    cli.add_argument("--version", required=True, help="Expected release version, e.g. 0.94b")
    cli.add_argument("--github-metadata", type=Path, help="Optional saved GitHub Releases API response")
    cli.add_argument("--docker-manifests", type=Path, help="Optional directory of <version>-<variant>.json registry replies")
    args = cli.parse_args()
    try:
        if args.github_metadata:
            require(args.github_metadata.stat().st_size <= MIB, "RELEASE_SIZE", "GitHub",
                    "Сократите ответ API выпуска до 1 МиБ, чтобы его прочитала старая панель.")
        saved = json.loads(args.github_metadata.read_bytes()) if args.github_metadata else None
        if args.github_metadata and saved is None:
            raise ValueError("Empty GitHub metadata")
        verify_kit(args.folder, args.version, github=saved, docker=args.docker_manifests)
    except ContractError as error:
        cli.exit(1, f"{error}\n")
    except (OSError, ValueError) as error:
        cli.exit(1, f"[RELEASE_GITHUB] {args.github_metadata} — проверьте JSON ответа GitHub ({error}).\n")
    print(f"OK v{args.version} | {len(IMAGES)} OCI | installers | " +
          ("GitHub metadata" if args.github_metadata else "GitHub unchecked") +
          (" | Docker metadata" if args.docker_manifests else " | Docker unchecked"))
