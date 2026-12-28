# Docker Hub installation and publication

The RouterOS bootstrap is [install-dockerhub.rsc](../../../scripts/install-dockerhub.rsc). The [English and Russian commands](../../../README.md#install) download that file to WinBox. The existing GitHub installer remains independent.

## Reproduce the public image set

Run from the repository root with Python 3.11 or newer. Put all eight official TARs in one local directory. Review the release metadata and the repository name before publication.

```sh
dir=experiments/ax3-lab/veth
repo=golddragon86/universal-vpn-core
python3 "$dir/hub_images.py" "$repo" /path/to/verified-release --aliases
python3 "$dir/dockerhub.py" "$repo" scripts/install-dockerhub.rsc
(cd "$dir" && python3 -m unittest test_render test_dockerhub)
```

The first command performs local checks only. The publisher verifies each archive against [BUILD-INFO.json](../../../version/0.92b/universal-vpn/BUILD-INFO.json), including the compressed and uncompressed layer digests, platform, configuration and manifest. The registry receives the original configuration and layer. RouterOS checks the configuration digest as its `image-id`.

For an existing public Docker Hub repository, add `--push` to the first command and enter a Docker access token at the terminal prompt. The command uploads each verified image and two multi-platform indexes. The optional `--aliases` flag seeds `latest` and `upx` during initial publication. The publisher refuses to replace a tag that points at a different digest. Promote moving aliases separately on later releases after validation. Run with `--verify` to compare public manifests without signing in.

## Installation behavior

- The menu identifies the CPU, shows the Full and UPX requirements and lists eligible storage. The Docker Hub disk check adds the matching archive size rounded up to MiB to the usual installation budget. This covers the transient compressed layer on the destination. RAM thresholds are estimates.
- Each architecture uses a versioned tag such as `0.92b-arm64-upx`. Only the small enable, disable and removal scripts come from the matching GitHub tag. Their byte counts and SHA-512 digests are embedded in the installer.
- When the global registry URL is empty and no credentials are saved, the installer selects Docker Hub temporarily. RouterOS 7.25.3 reported `no registry url set` when the URL was empty. The installer restores the URL after extraction. A different configured registry stops the installation before any changes.
- The VETH and a stopped container are prepared before the service configuration. The installer checks the extracted image before it enables startup. The existing routing script waits for the Rust panel, one Mihomo process and DNS. On a timeout, check the container log and storage before retrying.
- The standard script names, VETH, mount and environment lists are retained for the matching uninstall procedure. The installation refuses to replace an existing instance.
