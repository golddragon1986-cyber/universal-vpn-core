"""Encrypted local recovery journal for the 0.77b -> 0.8b transaction.

Version 1 authenticates the header, file order, names, lengths and metadata.
One AES-256-GCM key per write, derived with scrypt using a fresh random salt.
Record zero holds the index. Each subsequent 1 MiB block has its own nonce,
so handling large volumes never requires a second plaintext archive on disk.
"""
from __future__ import annotations

import io
import json
import os
from pathlib import Path, PureWindowsPath
import stat
import struct
import tempfile
import unicodedata

from cryptography.hazmat.primitives.ciphers.aead import AESGCM
from cryptography.hazmat.primitives.kdf.scrypt import Scrypt


_MAGIC = b"UVPNC08\x01"
_HEADER = struct.Struct(">8s16s8sI")
_TAG = 16
_BLOCK = 1024 * 1024
_MAX_DATA = 256 * _BLOCK
_MAX_INDEX = 16 * _BLOCK
_MAX_FILES = 65536


class VaultError(RuntimeError):
    """Only fixed messages may be logged by the migration tool."""


def _check(ok, message="Некорректный журнал восстановления"):
    if not ok:
        raise VaultError(message)


def _path(name):
    _check(isinstance(name, str) and 0 < len(name.encode("utf-8")) <= 4096)
    _check(not any(c in '\\:*?"<>|' or unicodedata.category(c) in ("Cc", "Cf") for c in name),
           "Небезопасное имя в журнале")
    parts = name.split("/")
    for part in parts:
        _check(part not in ("", ".", "..") and not part.endswith((" ", "."))
               and len(part.encode("utf-8")) <= 255 and not PureWindowsPath(part).is_reserved(),
               "Небезопасное имя в журнале")
    return unicodedata.normalize("NFC", name).casefold()


def _validate(meta, sizes):
    _check(isinstance(meta, dict) and isinstance(meta.get("tx"), str) and meta["tx"],
           "Нет идентификатора операции")
    dirs = meta.get("dirs", [])
    _check(isinstance(dirs, list) and isinstance(sizes, dict)
           and len(dirs) + len(sizes) <= _MAX_FILES)
    _check(all(type(n) is int and n >= 0 for n in sizes.values()))
    _check(sum(sizes.values()) <= _MAX_DATA, "Объём файлов превышает 256 МиБ")
    files = {_path(k) for k in sizes}
    names = files.union(_path(k) for k in dirs)
    _check(len(names) == len(dirs) + len(sizes), "Совпадающие имена в журнале")
    for name in names:
        parent = name.rpartition("/")[0]
        while parent:
            _check(parent not in files, "Файл и каталог в журнале совпадают")
            parent = parent.rpartition("/")[0]


def _cipher(password, salt):
    _check(isinstance(password, str) and password, "Укажите пароль журнала")
    kdf = Scrypt(salt=salt, length=32, n=2**16, r=8, p=1)
    return AESGCM(kdf.derive(password.encode("utf-8")))


def _encode(dst, password, meta, files):
    _check(isinstance(files, dict) and all(isinstance(v, bytes) for v in files.values()))
    sizes = {k: len(v) for k, v in files.items()}
    _validate(meta, sizes)
    index = json.dumps([meta, sizes], ensure_ascii=False, allow_nan=False,
                       separators=(",", ":")).encode("utf-8")
    _check(len(index) <= _MAX_INDEX, "Слишком большой индекс журнала")
    salt, prefix = os.urandom(16), os.urandom(8)
    head = _HEADER.pack(_MAGIC, salt, prefix, len(index))
    cipher = _cipher(password, salt)
    dst.write(head)
    dst.write(cipher.encrypt(prefix + bytes(4), index, head))
    record = 0
    for name in sizes:
        data = files[name]
        for offset in range(0, len(data), _BLOCK):
            record += 1
            nonce = prefix + record.to_bytes(4, "big")
            dst.write(cipher.encrypt(nonce, data[offset:offset + _BLOCK], head))


def _identity(path):
    try:
        s = path.lstat()
    except FileNotFoundError:
        return None
    _check(stat.S_ISREG(s.st_mode), "Журнал должен быть обычным файлом")
    return s.st_dev, s.st_ino, s.st_size, s.st_mtime_ns


def _decode(path, password, *, discard=False, expected=None):
    """Authenticate every record, including on replacement and readback."""
    _check(_identity(path) is not None, "Журнал восстановления не найден")
    with path.open("rb") as src:
        head = src.read(_HEADER.size)
        magic, salt, prefix, length = _HEADER.unpack(head)
        _check(magic == _MAGIC and 0 < length <= _MAX_INDEX)
        cipher = _cipher(password, salt)
        index = cipher.decrypt(prefix + bytes(4), src.read(length + _TAG), head)
        meta, sizes = json.loads(index.decode("utf-8"))
        _validate(meta, sizes)
        if expected is not None:
            _check(expected.keys() == sizes.keys() and
                   all(len(expected[k]) == sizes[k] for k in sizes))
        record, files = 0, {}
        for name, size in sizes.items():
            dest = None if discard else io.BytesIO()
            for offset in range(0, size, _BLOCK):
                record += 1
                nonce = prefix + record.to_bytes(4, "big")
                length = min(size - offset, _BLOCK)
                chunk = cipher.decrypt(nonce, src.read(length + _TAG), head)
                _check(len(chunk) == length)
                if expected is not None:
                    _check(chunk == expected[name][offset:offset + length])
                if dest is not None:
                    dest.write(chunk)
            if dest is not None:
                files[name] = dest.getvalue()
        _check(not src.read(1))
    return meta, files


def read(path: Path, password: str) -> tuple[dict, dict[str, bytes]]:
    """Return a fully authenticated snapshot or raise VaultError."""
    try:
        return _decode(Path(path), password)
    except VaultError:
        raise
    except Exception:
        raise VaultError("Журнал недоступен, повреждён или неверен пароль") from None


def write(path: Path, password: str, meta: dict, files: dict[str, bytes], *,
          replace: bool = False) -> None:
    """Create exclusively. A checkpoint may only replace the same transaction."""
    try:
        path = Path(path)
        path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
        original = _identity(path)
        if replace:
            previous, _ = _decode(path, password, discard=True)
            _check(previous["tx"] == meta["tx"], "Журнал относится к другой операции")
        else:
            _check(original is None, "Журнал уже существует")
        # A private temporary file on the same filesystem contains only ciphertext.
        with tempfile.TemporaryDirectory(dir=path.parent) as work:
            part = Path(work) / "journal"
            with os.fdopen(os.open(part, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600), "wb") as dst:
                _encode(dst, password, meta, files)
                dst.flush()
                os.fsync(dst.fileno())
            check_meta, _ = _decode(part, password, discard=True, expected=files)
            _check(check_meta == meta, "Не совпали данные при проверке журнала")
            _check(_identity(path) == original, "Журнал изменился во время записи")
            if replace:
                os.replace(part, path)
            elif os.name == "nt":
                os.rename(part, path)  # On Windows this fails if the name exists.
            else:
                os.link(part, path)  # Atomic no-clobber publication on POSIX.
        if os.name == "posix":
            fd = os.open(path.parent, os.O_RDONLY | os.O_DIRECTORY)
            try:
                os.fsync(fd)
            finally:
                os.close(fd)
    except VaultError:
        raise
    except Exception:
        raise VaultError("Не удалось записать или проверить журнал восстановления") from None
