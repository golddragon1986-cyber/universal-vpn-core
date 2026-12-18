{
# Universal VPN Core 0.81b. Prepare the panel only, activation is performed in Components.
:local c [/container find where name="universal-vpn-core" and interface="uvpn-main-veth" and running=yes]
:if ([:len $c]!=1) do={ :error "Expected one running universal-vpn-core container" }
:local current [/container get $c image-id]
:local params ""
# TAR, bytes, SHA-256, layer, existing core and panel, incoming panel, required free KiB
:if ($current="7ac5de5217b066072ef38fd21b0e269eea26cdf55d8b9b5a2d64dc9cd4571566") do={ :set params "universal-vpn-core-armv7.tar 29470720 3dcca577265917a77422d405b740b9fea5a93685997da235286fcf5fe16c25f4 f22f5b8367379890b4bd59042268cf41546cc64091fbd729ea9a7ba450ca5a0b 6a7cc95ec05929fdf48fc3645d70f9b2db6f1a5aac276f9c4d492f78662cbdfa 45eb9dd27c75488c1194cdfc845bb7e9e83bf7272e5d0f42d45b3a2451925e85 989a37098d877548e30e823d884b8917854ac5616e3dcdbbb96314f2b4b97f31 9642" }
:if ($current="d4777a19c71c5102a0421e2075619cf692384b59c82baaff184ff0c576361016") do={ :set params "universal-vpn-core-armv7.tar 29470720 3dcca577265917a77422d405b740b9fea5a93685997da235286fcf5fe16c25f4 f22f5b8367379890b4bd59042268cf41546cc64091fbd729ea9a7ba450ca5a0b 6a7cc95ec05929fdf48fc3645d70f9b2db6f1a5aac276f9c4d492f78662cbdfa 45eb9dd27c75488c1194cdfc845bb7e9e83bf7272e5d0f42d45b3a2451925e85 989a37098d877548e30e823d884b8917854ac5616e3dcdbbb96314f2b4b97f31 9642" }
:if ($current="e4eb0f6d9aea6c86b125afbb558fb4a46d5e799bd654130e4af83f2acd45253d") do={ :set params "universal-vpn-core-armv7-upx.tar 20305920 e359c14d6d09d22629ad3e82ef69ee2f4850802323d1a7ebdd490db56c4027cc 90f9089428feed6495a3e1291b8d60b917e67be9d12e96af7ade7af2db683c76 99ac2fa37f0413b2214e237899c2ead2f10f15d8fa69e236a07def7abe700eee 5625270620f01fea6eab476d9231563efaeaf1f2f71a5136ac762135f064e061 399571659a4b6839f41c412fecb0934cf931c65bd7f99bfe3a2b831e49180012 4764" }
:if ($current="cba3d2fa2bf45d58fbc0a9943ba6ac69a3efbf1754f2415a9287e5500c0db94a") do={ :set params "universal-vpn-core-armv7-upx.tar 20305920 e359c14d6d09d22629ad3e82ef69ee2f4850802323d1a7ebdd490db56c4027cc 90f9089428feed6495a3e1291b8d60b917e67be9d12e96af7ade7af2db683c76 99ac2fa37f0413b2214e237899c2ead2f10f15d8fa69e236a07def7abe700eee 5625270620f01fea6eab476d9231563efaeaf1f2f71a5136ac762135f064e061 399571659a4b6839f41c412fecb0934cf931c65bd7f99bfe3a2b831e49180012 4764" }
:if ($current="45f42939f43d1e76c1944e749fa08d90440a89c90145d55e2bf94a69ea600ff0") do={ :set params "universal-vpn-core-arm64.tar 30136320 1b627ac31616536b0b9943cdbf956d6c8b55d63bfa526ddcf0c7de2c6e0be590 6f9647ae6f5cc1605f553985088b72d432cbc9226c1b70a970f7d8b7a74669ba 4596ee2d7ed1f6f06b1ad7537daa82ce30db24e07b85d796af18cef8ce91d9ea 9668e1d24384991cc67376ee550d3b1e4b3fd3fe3ef0c4c36fa605abb3c9b0f3 05d67cb564ddad8857a1fdd2c1a14cc633f2ecc8dc1ce6ea42e3f9d07c6926d7 9549" }
:if ($current="19b5738112bf4e64c3029b3f3f4afb5a36260cc08ae478eb60dce08ae75bef51") do={ :set params "universal-vpn-core-arm64.tar 30136320 1b627ac31616536b0b9943cdbf956d6c8b55d63bfa526ddcf0c7de2c6e0be590 6f9647ae6f5cc1605f553985088b72d432cbc9226c1b70a970f7d8b7a74669ba 4596ee2d7ed1f6f06b1ad7537daa82ce30db24e07b85d796af18cef8ce91d9ea 9668e1d24384991cc67376ee550d3b1e4b3fd3fe3ef0c4c36fa605abb3c9b0f3 05d67cb564ddad8857a1fdd2c1a14cc633f2ecc8dc1ce6ea42e3f9d07c6926d7 9549" }
:if ($current="580239efcfcde773b410666efb46e88d7b23e863b6f0c14aed5cd9f0cecf3f17") do={ :set params "universal-vpn-core-arm64-upx.tar 21872640 cdacfe67260506cd85ba8708155bf0e476d812c2e15f46947c1ed053a77af232 ac91d44144ed5f71c093783e6b23fe79b4f2c65c1f32cb7601cb60352b2447b7 615fa3f05800aa1895ba77a23bdffb58094992a36e4eeb78786a13bad61ba6b9 8d60ddee20d18e51527d3371e90603eac820e279f7c78b0b08ff914e5265a2b0 b7a2edba0a89b02a4c2262c12aba6896b4938603d29d88c9aaa2c915c2cb8d2f 4779" }
:if ($current="98e51846595aee591fb42a9a12a7ed2a782d58c346b902a8bb856884b137da54") do={ :set params "universal-vpn-core-arm64-upx.tar 21872640 cdacfe67260506cd85ba8708155bf0e476d812c2e15f46947c1ed053a77af232 ac91d44144ed5f71c093783e6b23fe79b4f2c65c1f32cb7601cb60352b2447b7 615fa3f05800aa1895ba77a23bdffb58094992a36e4eeb78786a13bad61ba6b9 8d60ddee20d18e51527d3371e90603eac820e279f7c78b0b08ff914e5265a2b0 b7a2edba0a89b02a4c2262c12aba6896b4938603d29d88c9aaa2c915c2cb8d2f 4779" }
:if ([:len $params]=0) do={ :error "Expected official image 0.8b or 0.77b with 0.8b components" }
:if ([/system resource get free-memory]<67108864) do={ :error "Please free at least 64 MiB of RAM" }
:local program ""
:set program ($program . "# Run inside the existing container via RouterOS. Only the supervisor activates the new file.\n")
:set program ($program . "set -eu\n")
:set program ($program . "set -o pipefail\n")
:set program ($program . "umask 077\n")
:set program ($program . "export PATH=/usr/bin:/bin:/usr/sbin:/sbin\n")
:set program ($program . "cd /usr/local/lib/uvpnc-updates\n")
:set program ($program . "fail() { echo \"STOP: \$*\" >&2; exit 1; }\n")
:set program ($program . "hash() { sha256sum \"\$1\" | cut -d \" \" -f 1; }\n")
:set program ($program . "idle() {\n")
:set program ($program . "  test -s /run/uvpnc-watch && test -s /run/uvpnc-ready || fail \"Supervisor is not ready\"\n")
:set program ($program . "  for f in transaction /run/uvpnc-update.json mihomo.rescue panel.rescue mihomo.next mihomo.next.sha256; do\n")
:set program ($program . "    test ! -e \"\$f\" && test ! -L \"\$f\" || fail \"Another update is in progress\"\n")
:set program ($program . "  done\n")
:set program ($program . "  test \"\$(hash /mihomo)\" = \"\$1\" || fail \"Expected the original 0.8b Mihomo\"\n")
:set program ($program . "  test \"\$(hash /usr/local/bin/uvpnc-lab)\" = \"\$2\" || fail \"Expected the original 0.8b panel\"\n")
:set program ($program . "}\n")
:set program ($program . "space() {\n")
:set program ($program . "  need=\$2\n")
:set program ($program . "  set -- \$(df -Pk \"\$1\" | tail -1)\n")
:set program ($program . "  test \"\$4\" -gt \"\$need\" || fail \"Not enough space\"\n")
:set program ($program . "}\n")
:set program ($program . "exec 9<.\n")
:set program ($program . "flock -n 9 || fail \"Preparation already running\"\n")
:set program ($program . "idle \"\$5\" \"\$6\"\n")
:set program ($program . "for f in panel.next panel.next.sha256; do\n")
:set program ($program . "  test ! -L \"\$f\" || fail \"Unsafe update path\"\n")
:set program ($program . "done\n")
:set program ($program . "if test -e panel.next.sha256; then\n")
:set program ($program . "  test -f panel.next && test -f panel.next.sha256 && test \"\$(cat panel.next.sha256)\" = \"\$7\" || fail \"Different or incomplete update\"\n")
:set program ($program . "fi\n")
:set program ($program . "tmp=\$(mktemp -d ./stage081.XXXXXXXX)\n")
:set program ($program . "arc=\n")
:set program ($program . "clean() {\n")
:set program ($program . "  if test -n \"\$arc\"; then rm -f \"\$arc\"; fi\n")
:set program ($program . "  rm -f \"\$tmp/usr/local/bin/uvpnc-lab\" \"\$tmp/pin\"\n")
:set program ($program . "  rmdir \"\$tmp/usr/local/bin\" \"\$tmp/usr/local\" \"\$tmp/usr\" \"\$tmp\" 2>/dev/null || :\n")
:set program ($program . "}\n")
:set program ($program . "trap clean EXIT\n")
:set program ($program . "trap \"exit 1\" HUP INT TERM\n")
:set program ($program . "if test -e panel.next; then\n")
:set program ($program . "  test -f panel.next && test \"\$(hash panel.next)\" = \"\$7\" || fail \"A different panel is staged\"\n")
:set program ($program . "else\n")
:set program ($program . "  space . \"\$8\"\n")
:set program ($program . "  space /dev/shm \"\$(( \$2 / 1024 + 1024 ))\"\n")
:set program ($program . "  arc=\$(mktemp /dev/shm/uv081.XXXXXXXX)\n")
:set program ($program . "  echo \"Downloading \$1 to RAM\"\n")
:set program ($program . "  wget -q -T 100 -Y off -O - \"https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.81b/\$1\" | head -c \"\$(( \$2 + 1 ))\" > \"\$arc\" || fail \"GitHub download failed\"\n")
:set program ($program . "  test \"\$(wc -c < \"\$arc\")\" -eq \"\$2\" && test \"\$(hash \"\$arc\")\" = \"\$3\" || fail \"Invalid archive\"\n")
:set program ($program . "  tar -xOf \"\$arc\" \"blobs/sha256/\$4\" | tar -xzf - -C \"\$tmp\" usr/local/bin/uvpnc-lab || fail \"Cannot read OCI layer\"\n")
:set program ($program . "  test \"\$(hash \"\$tmp/usr/local/bin/uvpnc-lab\")\" = \"\$7\" || fail \"Invalid panel\"\n")
:set program ($program . "  idle \"\$5\" \"\$6\"\n")
:set program ($program . "  chmod 755 \"\$tmp/usr/local/bin/uvpnc-lab\"\n")
:set program ($program . "  ln \"\$tmp/usr/local/bin/uvpnc-lab\" panel.next\n")
:set program ($program . "fi\n")
:set program ($program . "if test ! -e panel.next.sha256; then\n")
:set program ($program . "  printf \"%s\" \"\$7\" > \"\$tmp/pin\"\n")
:set program ($program . "  ln \"\$tmp/pin\" panel.next.sha256\n")
:set program ($program . "fi\n")
:set program ($program . "sync\n")
:set program ($program . "echo \"Ready. Components > Local updates > Check builds > Panel > Install. SHA-256 \$(echo \"\$7\" | cut -c1-12)\"\n")
:put "Preparing the 0.81b panel. Keep this terminal open until Ready."
:if ([:len [/container find where name="universal-vpn-core" and interface="uvpn-main-veth" and image-id=$current and running=yes]]!=1) do={ :error "Container changed" }
/container shell $c cmd=("/bin/sh -c '" . $program . "' prepare " . $params)
}
