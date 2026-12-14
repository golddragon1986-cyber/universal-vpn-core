#!/usr/bin/env python3
"""Stage a trusted ARM update locally. Never execute, fetch or install the input."""
import argparse
import hashlib
import os
from pathlib import Path
import re
import stat
import struct

LIMIT = 150_000_000
MARKERS = {
    "panel": b"UVPNC-AX3-SUPERVISOR-1",
    "mihomo": b"uvpnc-accounting-dns-v1",
}


def check_static(data, arch):
    """Check little-endian ELF load ranges, interpreter and static PIE dependencies."""
    if arch not in ("arm64", "armv7"):
        raise ValueError("Unsupported architecture")
    arm32 = arch == "armv7"
    elf_class, expected_machine, hdr_len, ph_len = (1, 40, 52, 32) if arm32 else (2, 183, 64, 56)
    if (len(data) < hdr_len or data[:7] != b"\x7fELF" + bytes([elf_class, 1, 1])
            or data[7] not in (0, 3) or b"UPX!" in data[:4096]):
        raise ValueError(f"Expected an unpacked {arch} Linux executable")
    kind, machine, version, entry, offset = struct.unpack_from("<HHIII" if arm32 else "<HHIQQ", data, 16)
    header, width, count = struct.unpack_from("<HHH", data, hdr_len - 12)
    if (kind not in (2, 3) or machine != expected_machine or version != 1 or not entry
            or header != hdr_len or width != ph_len or not 1 <= count <= 256
            or offset < header or offset + width * count > len(data)):
        raise ValueError(f"Invalid {arch} executable header")
    if arm32 and data[39] != 5:
        raise ValueError("Expected ARM EABI5")
    executable = False
    for i in range(count):
        pos = offset + i * width
        if arm32:
            segment, start, addr, _, size, mem, flags = struct.unpack_from("<7I", data, pos)
        else:
            segment, flags, start, addr, _, size, mem = struct.unpack_from("<IIQQQQQ", data, pos)
        if start + size > len(data):
            raise ValueError("Truncated ELF segment")
        if segment == 1:  # PT_LOAD
            if size > mem:
                raise ValueError("Invalid ELF load range")
            if flags & 1 and addr <= entry < addr + size:
                executable = True
        if segment == 3:  # PT_INTERP
            raise ValueError("An external ELF interpreter is not supported")
        if segment == 2:  # PT_DYNAMIC can occur in a static PIE.
            stride = 8 if arm32 else 16
            if size % stride:
                raise ValueError("Invalid ELF dynamic table")
            for pos in range(start, start + size, stride):
                tag, = struct.unpack_from("<I" if arm32 else "<Q", data, pos)
                if tag == 0:
                    break
                if tag == 1:  # DT_NEEDED
                    raise ValueError("Shared library dependencies are not supported")
            else:
                raise ValueError("Unterminated ELF dynamic table")
    if not executable:
        raise ValueError("No executable entry point")
    return data


def check_binary(component, data, arch="arm64"):
    if component not in MARKERS:
        raise ValueError("Choose panel or mihomo")
    check_static(data, arch)
    # A build marker catches accidental mix-ups. SHA-256 must come from the
    # trusted build. Final ABI/version checks run only inside the supervisor.
    if MARKERS[component] not in data:
        raise ValueError(f"Missing compatibility marker for {component}")


def stage(component, source, expected, output, *, upx=None, arch="arm64"):
    if not re.fullmatch(r"[a-fA-F0-9]{64}", expected):
        raise ValueError("Expected SHA-256 as 64 hex digits")
    meta = source.lstat()
    if not stat.S_ISREG(meta.st_mode) or not 64 <= meta.st_size <= LIMIT:
        raise ValueError("Expected a regular executable within the update size limit")
    with source.open("rb") as stream:
        data = stream.read(LIMIT + 1)
    digest = hashlib.sha256(data).hexdigest()
    if len(data) != meta.st_size or digest != expected.lower():
        raise ValueError("Input changed or SHA-256 does not match the trusted build")
    check_binary(component, data, arch)
    if upx is not None:
        if component != "panel":
            raise ValueError("UPX staging is available only for the panel")
        from build import oci
        # Same ELF checks, UPX self-test and byte-for-byte round trip as the image.
        data, _ = oci["pack_core"](data, upx, None, flags=("-7",), arch=arch)
        if b"UPX!" not in data[:4096]:
            raise ValueError("Missing UPX header in packed panel")
        digest = hashlib.sha256(data).hexdigest()
    output.mkdir(mode=0o700)
    created = []
    try:
        for suffix, payload, mode in [
            (".next", data, 0o755), (".next.sha256", digest.encode("ascii"), 0o600)
        ]:
            target = output / (component + suffix)
            with target.open("xb") as stream:
                created.append(target)
                stream.write(payload)
                stream.flush()
                if os.name == "posix":
                    os.fchmod(stream.fileno(), mode)
                os.fsync(stream.fileno())
    except BaseException:
        for path in created:
            path.unlink(missing_ok=True)
        output.rmdir()
        raise
    return digest


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("component", choices=MARKERS)
    parser.add_argument("source", type=Path, help="trusted static Linux ARM binary")
    parser.add_argument("--arch", choices=("arm64", "armv7"), default="arm64")
    parser.add_argument("--sha256", required=True, help="expected SHA-256 from the trusted build")
    parser.add_argument("--output", type=Path, required=True, help="new local directory")
    parser.add_argument("--upx", type=Path, help="pack the verified panel with this trusted UPX tool")
    args = parser.parse_args()
    try:
        digest = stage(args.component, args.source, args.sha256, args.output, upx=args.upx, arch=args.arch)
    except (ValueError, OSError) as exc:
        parser.error(str(exc))
    print(f"{args.output} · {args.component}.next · SHA-256 {digest}")


if __name__ == "__main__":
    main()
