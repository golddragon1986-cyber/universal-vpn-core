"""Build the compatibility cores from the verified 0.93b Fix 1 source."""
import argparse
import hashlib
import os
from pathlib import Path
import shlex
import subprocess
import tempfile
import zipfile

SOURCE_SHA256 = "9524a217716174b0fe68cdfc6d6a14fb74427df0d9add6c0e7967b4da323c91b"
PATCH = Path(__file__).resolve().parents[2] / "patches/mihomo-093-compat.patch"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("arch", choices=("armv7", "arm64", "386", "amd64"))
    parser.add_argument("--test", action="store_true", help="Run native Go tests before cross-compilation")
    args = parser.parse_args()
    if hashlib.sha256(args.archive.read_bytes()).hexdigest() != SOURCE_SHA256:
        parser.error("Expected the original uvpnc-0.93b-fix1-source.zip")
    env = dict(os.environ, CGO_ENABLED="0", GOTOOLCHAIN="local", GOENV="off", GOWORK="off", GOFLAGS="")
    for key in ("GOOS", "GOARCH", "GOARM", "GOARM64", "GOAMD64", "GO386"):
        env.pop(key, None)
    if "go1.27.5 " not in subprocess.check_output(["go", "version"], env=env, text=True):
        parser.error("Use Go 1.27.5")
    out = args.out.resolve()
    name = "base" if args.arch == "armv7" else "meter2"
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix=args.arch + "-", dir=out) as folder:
        build(args, out, env, name, Path(folder))


def build(args, out, env, name, work):
    env["GIT_CEILING_DIRECTORIES"] = str(work)
    with zipfile.ZipFile(args.archive) as source:
        for member in source.namelist():
            if member.startswith(name + "/"):
                source.extract(member, work)
        recipe = source.read("rebuild.sh").decode()
    tree = work / name

    def run(*cmd):
        subprocess.run(cmd, check=True, env=env, cwd=tree)

    run("git", "-c", "core.autocrlf=false", "apply", "--no-index", str(PATCH))
    if not (tree / "adapter/outbound/uvpnc_compat_test.go").is_file():
        raise RuntimeError("Compatibility patch missing")
    if args.test:
        run("go", "test", "-mod=readonly", "-buildvcs=false", "-tags", "with_gvisor",
            "-count=1", "-run", "(?i)^testuvpnc", "./adapter/outbound", "./config",
            "./tunnel", "./tunnel/statistic", "./hub/executor", "./hub/route")
    env.update(GOOS="linux", GOARCH="arm" if args.arch == "armv7" else args.arch)
    if args.arch == "armv7":
        env["GOARM"] = "7"
    elif args.arch == "arm64":
        env["GOARM64"] = "v8.0"
    elif args.arch == "386":
        env["GO386"] = "sse2"
    else:
        env["GOAMD64"] = "v1"
    line = next(s.strip() for s in recipe.splitlines() if s.strip().startswith("go build "))
    command = shlex.split(line.replace("with_gvisor,no_naive", "with_gvisor")
                          .replace("+uvpnc-rule-ids-v1", "+uvpnc-rule-ids-v1+uvpnc-compat-v1"))
    binary = out / ("mihomo-" + args.arch)
    command[command.index("-o") + 1] = str(binary)
    run(*command)
    print(hashlib.sha256(binary.read_bytes()).hexdigest(), binary.name, binary.stat().st_size)


if __name__ == "__main__":
    main()
