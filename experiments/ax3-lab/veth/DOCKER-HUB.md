# Docker Hub installation and publication

The RouterOS bootstrap is [install-dockerhub.rsc](../../../scripts/install-dockerhub.rsc). The [English and Russian commands](../../../README.md#install) download that file to WinBox. The existing GitHub installer remains independent.

## Release channels

The [0.98b release](../../../version/0.98b/universal-vpn/README.md) provides the Full index `0.98b` and the UPX index `0.98b-upx`. Each includes Linux ARMv7, ARM64, 386 and AMD64. The RouterOS installer selects a versioned per-platform tag and checks the configuration digest. The public aliases `latest` and `upx` follow the verified Full and UPX indexes respectively.

The 0.98b images reuse the 0.971b Mihomo layer for the matching platform and variant. Both the Alpine base and the panel changed. Full and UPX share the base within each platform. New installations include the profile worker. See [the upgrade instructions](../../../version/0.98b/universal-vpn/README.md#upgrade) for an existing installation.

## Image formats with the same filesystem

The GitHub release keeps the eight original `universal-vpn-core-<platform>.tar` names. Each TAR contains a **single layer** so that 0.93b and Fix 1 can extract a new panel. The registry publisher takes the eight **three-layer** TARs from the kit's `registry/` directory. Do not copy the registry TARs over the GitHub assets. The release checker compares the full filesystem and runtime configuration of each pair.

The top-level fields of each BUILD-INFO image row describe the GitHub archive. Its nested `registry` field pins the Docker Hub configuration ID, archive hash, byte count and ordered layer descriptors. Source selection also selects the matching ID. Historical kits without `registry` use a single identity for both paths. Both formats keep the same panel and core binaries.

Users on 0.93b or 0.93b Fix 1 first update **Panel** in Components and reload the page. The panel version changes, but the original container VERSION remains intact. They can then choose **Container image** with the Docker Hub source to switch to the multi-layer image. This requires a compatible, publicly available beta release that the old catalog can discover.

Old clients only accept a `v…b` tag returned by GitHub's latest endpoint. A release such as `v0.95rc` cannot be the only available upgrade for 0.93b. Keep the compatible beta available to old clients. New panels also support explicit selection of an RC marked as a GitHub pre-release. Drafts remain excluded.

## Building 0.98b

The builder creates deterministic gzip layers for the base filesystem, `/mihomo` and the panel. The panel layer includes `/usr/local/bin/uvpnc-lab` and files under `/usr/local/lib/mihomo-panel/`, including VERSION and notices. Release labels are in the OCI configuration. The build verifies the original permissions, owners, links and contents and rejects overlapping paths or whiteouts. Reuse the same Python and compression toolchain to keep the compressed digests stable.

Set `UVPNC_BUILD_VERSION` when compiling all four panel binaries. Use the same version for the archive builder. The following commands illustrate a local candidate. Prepare the input binaries as described in the release checks. Keep the 0.91b reference kit intact. Include the four verified Alpine archives in the inputs as described in [BUILD-0.98b.md](../BUILD-0.98b.md).

```sh
lab=experiments/ax3-lab
ver=0.98b
kit=work/release-$ver
python3 "$lab/build_release_092.py" --base work/release-0.91b --inputs work/input --output "$kit" --release "$ver" --core-source work/release-0.971b/mihomo-1.19.36-uvpnc-source.zip --upx /path/to/upx --revision "$(git rev-parse HEAD)"
python3 "$lab/veth/render.py" "$kit" --github
python3 "$lab/veth/dockerhub.py" golddragon86/universal-vpn-core "$kit/install-dockerhub.rsc" --kit "$kit"
python3 "$lab/veth/render.py" "$kit" --github
python3 "$lab/veth/hub_images.py" golddragon86/universal-vpn-core "$kit"
```

The source ZIP must match the pinned 0.971b package and the core binaries. The second rendering refreshes SHA256SUMS. The last command builds and validates both indexes locally. The scripts need the matching published release and registry tags for live use. Leave historical installer bytes and tags untouched.

RouterOS uses a private `layer-dir` next to the installation's data volume. Reserve it for RouterOS. Keep application data and logs outside it. A registry update reuses existing lower layers. Archive downloads still transfer an entire TAR. After a successful switch the worker releases only old unreferenced container stores in the private directory. It does not prune global or unrelated caches. A failed trial preserves rollback layers. A first migration from a monolithic image requires space for the new layout.

## Reproduce the public image set

Run from the repository root with Python 3.11 or newer. Put all eight official TARs in one local directory. Review the release metadata and the repository name before publication.

```sh
dir=experiments/ax3-lab/veth
repo=golddragon86/universal-vpn-core
python3 "$dir/hub_images.py" "$repo" /path/to/verified-release --aliases
python3 "$dir/dockerhub.py" "$repo" /path/to/verified-release/install-dockerhub.rsc --kit /path/to/verified-release
(cd "$dir" && python3 -m unittest test_render test_dockerhub)
```

The first command performs local checks only. The publisher verifies each archive against [BUILD-INFO.json](../../../version/0.98b/universal-vpn/BUILD-INFO.json), including the compressed and uncompressed layer digests, platform, configuration and manifest. It uploads missing layers and the corresponding configuration. RouterOS checks the configuration digest as its `image-id`.

For an existing public Docker Hub repository, add `--push` to the first command and enter a Docker access token at the terminal prompt. The command uploads each verified image and two multi-platform indexes. The optional `--aliases` flag seeds `latest` and `upx` during initial publication. The publisher refuses to replace a tag that points at a different digest. Promote moving aliases separately on later releases after validation. Run with `--verify` to compare public manifests without signing in.

## Installation behavior

- The menu identifies the CPU, shows the Full and UPX requirements and lists eligible storage. Both installers use the same disk and RAM thresholds. The Docker Hub installer creates a temporary RAM disk named `uvpn098hub` with a 64 MiB limit. The permanent root filesystem and data stay on the selected drive. RAM thresholds are estimates.
- Each architecture uses a versioned tag such as `0.98b-arm64-upx`. The installer fetches steps 02–05 from the matching GitHub tag and checks their byte counts and SHA-512 digests.
- When the global registry URL is empty and no credentials are saved, the installer selects Docker Hub temporarily. RouterOS 7.25.3 reported `no registry url set` when the URL was empty. The installer temporarily selects the RAM disk for `tmpdir`, restores both settings after extraction and removes only its own empty RAM disk. Do not start other image pulls while the shared temporary directory is in use. A different configured registry stops the installation before any changes.
- The VETH and a stopped container are prepared before the service configuration. The installer checks the extracted image before it enables startup. The existing routing script waits for the Rust panel, one Mihomo process and DNS. On a timeout, check the container log and storage before retrying.
- The standard script names, VETH, mount and environment lists are retained for the matching uninstall procedure. The installation refuses to replace an existing instance.

## Measurements for the 0.92b installer

On ARM64 CHR 7.25.3, the Full installation started with 89,784,320 bytes free on the destination and finished with 13,168,640 bytes free. The peak observed RAM disk usage was 27,500,544 bytes. A smaller 48,000,000-byte temporary disk was rejected by RouterOS even though the compressed layer was smaller. With the 64 MiB limit, the pull, image check, startup and routing checks passed. The limit caps allocation and does not reserve the entire capacity.

On x86-64 CHR 7.25.3, Full temporarily used 112,054,272 bytes on the destination when the layer was downloaded to the same drive. With RAM staging the layer went to `uvpn092hub`. The previous temporary directory was restored. The installer refused an existing RAM disk with the same name and left it in place.

The measurements are from virtual machines. File system overhead, available memory and workload on physical routers can differ. The permanent container never depends on the temporary RAM disk.
