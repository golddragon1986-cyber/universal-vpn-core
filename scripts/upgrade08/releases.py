"""Pinned 0.77b and 0.8b release inputs. Resolve both kits before taking a router offline."""
from __future__ import annotations

import hashlib
import json
import os
import re
import stat
import tempfile
import urllib.parse
import urllib.request
from dataclasses import dataclass
from pathlib import Path


# SHA256 of the LF-terminated version/<version>/universal-vpn/SHA256SUMS in Git.
PINS = {
    "0.77b": "53e17d96b479f3e46c60fc3e2e15656f2cb9bafc544baf1abcda215de6f86b69",
    "0.8b": "b67d071a1c99929797e33c715146d7e620525eb3ebf6a4455351224c0ae9123e",
}
SCRIPTS = ("01-install.rsc", "02-enable-routing.rsc", "03-disable-routing.rsc", "04-uninstall.rsc")
_PLATFORMS = {"armv7": "linux/arm/v7", "arm64": "linux/arm64"}
_ARCHIVES = {
    f"universal-vpn-core-{arch}{suffix}.tar": (platform, suffix)
    for arch, platform in _PLATFORMS.items() for suffix in ("", "-upx")
}
_BASE = "https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download"
_HOSTS = {"github.com", "release-assets.githubusercontent.com",
          "objects.githubusercontent.com", "github-releases.githubusercontent.com"}


def _check_url(url: str) -> None:
    parts = urllib.parse.urlsplit(url)
    if parts.scheme != "https" or parts.netloc.lower() not in _HOSTS:
        raise RuntimeError("Недопустимый адрес загрузки GitHub")


class _ReleaseRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        _check_url(newurl)
        return super().redirect_request(req, fp, code, msg, headers, newurl)


def _download(version: str, name: str, limit: int) -> bytes:
    req = urllib.request.Request(f"{_BASE}/v{version}/{name}",
                                 headers={"User-Agent": "Universal-VPN-Core-upgrade"})
    with urllib.request.build_opener(_ReleaseRedirect()).open(req, timeout=120) as response:
        _check_url(response.geturl())
        if response.status != 200:
            raise RuntimeError(f"GitHub не вернул файл {name}")
        return response.read(limit + 1)


def _verified(directory: Path, version: str, name: str, digest: str, offline: bool,
              size: int | None = None) -> bytes:
    # Metadata and scripts are below the RouterOS script limit. For a TAR, only
    # the exact size from the already authenticated BUILD-INFO.json is allowed.
    limit = 65535 if size is None else size
    path = directory / name
    try:
        mode = path.lstat().st_mode
    except FileNotFoundError:
        if offline:
            raise RuntimeError(f"В локальном комплекте нет {path}") from None
        mode = None
    if mode is None:
        data = _download(version, name, limit)
    else:
        if not stat.S_ISREG(mode):
            raise RuntimeError(f"Ожидался обычный файл {path}")
        with path.open("rb") as f:
            data = f.read(limit + 1)
    if (len(data) > limit or (size is not None and len(data) != size)
            or hashlib.sha256(data).hexdigest() != digest):
        raise RuntimeError(f"Не совпадает размер или SHA-256 файла {path}")
    if mode is None:
        directory.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=directory) as work:
            part = Path(work) / name
            with part.open("xb") as tmp:
                tmp.write(data)
                tmp.flush()
                os.fsync(tmp.fileno())
            if path.exists() or path.is_symlink():
                raise RuntimeError(f"Файл появился во время загрузки {path}")
            part.replace(path)
    return data


@dataclass(frozen=True)
class Kit:
    version: str
    images: dict[str, dict]
    sums: dict[str, str]
    scripts: dict[str, bytes]
    _directory: Path
    _offline: bool

    @staticmethod
    def filename(arch: str, upx: bool) -> str:
        if arch not in _PLATFORMS or not isinstance(upx, bool):
            raise RuntimeError("Выберите armv7 или arm64 и укажите вариант UPX")
        return f"universal-vpn-core-{arch}{'-upx' if upx else ''}.tar"

    def archive(self, name: str) -> Path:
        if name not in _ARCHIVES:
            raise RuntimeError("Неизвестный образ Universal VPN Core")
        _verified(self._directory, self.version, name, self.sums[name],
                  self._offline, self.images[name]["bytes"])
        return self._directory / name


def _kit(directory: Path, version: str, offline: bool) -> Kit:
    if directory.is_symlink():
        raise RuntimeError(f"Недопустимая ссылка на каталог {directory}")
    manifest = _verified(directory, version, "SHA256SUMS", PINS[version], offline)
    sums = {}
    for line in manifest.decode("ascii").splitlines():
        match = re.fullmatch(r"([a-f0-9]{64})  ([a-zA-Z0-9][a-zA-Z0-9._-]*)", line)
        if not match or match[2] in sums:
            raise RuntimeError(f"Некорректный SHA256SUMS для {version}")
        sums[match[2]] = match[1]
    if not {*SCRIPTS, *_ARCHIVES, "BUILD-INFO.json"} <= sums.keys():
        raise RuntimeError(f"Неполный SHA256SUMS для {version}")
    info = json.loads(_verified(directory, version, "BUILD-INFO.json", sums["BUILD-INFO.json"], offline))
    images = info["images"]
    if info["version"] != version or images.keys() != _ARCHIVES.keys():
        raise RuntimeError(f"Неожиданный комплект образов {version}")
    for name, (platform, suffix) in _ARCHIVES.items():
        row = images[name]
        if (row["version"] != version + suffix or row["platform"] != platform
                or row["sha256"] != sums[name] or not re.fullmatch(r"[a-f0-9]{64}", row["image_id"])
                or type(row["bytes"]) is not int or not 0 < row["bytes"] <= 32 * 1024**2):
            raise RuntimeError(f"Неверные метаданные образа {name}")
    scripts = {name: _verified(directory, version, name, sums[name], offline) for name in SCRIPTS}
    return Kit(version, images, sums, scripts, directory, offline)


def load(cache: Path, *, offline: bool = False) -> dict[str, Kit]:
    """Load the four management scripts and metadata per version, fetching TARs only on demand."""
    return {v: _kit(Path(cache) / f"release-{v}", v, offline) for v in PINS}
