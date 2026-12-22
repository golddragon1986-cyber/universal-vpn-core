{
# Universal VPN Core 0.83b. Prepare the panel only, activation is performed in Components.
:local c [/container find where name="universal-vpn-core" and interface="uvpn-main-veth" and running=yes]
:if ([:len $c]!=1) do={ :error "Expected one running universal-vpn-core container" }
:local current [/container get $c image-id]
:local params ""
# TAR, bytes, SHA-256, layer, core, 0.8b panel, incoming panel, free KiB, 0.81b panel, 0.82b panel
:if ($current="7ac5de5217b066072ef38fd21b0e269eea26cdf55d8b9b5a2d64dc9cd4571566") do={ :set params "universal-vpn-core-armv7.tar 29521920 df231390f441b26f2a93cc25d44cf60f26a0e4d82197ae4e5240b7814f982768 5c8ea6ec793c15f6cde1f2f1cb1f3ff4d1d4ea0b0cbcd9ad9a8f9706c9657eae 6a7cc95ec05929fdf48fc3645d70f9b2db6f1a5aac276f9c4d492f78662cbdfa 45eb9dd27c75488c1194cdfc845bb7e9e83bf7272e5d0f42d45b3a2451925e85 10d7bf78c7efdc00349c460da8bfc19e7d9c4c7a57e1646605fd8d97814a1a19 15905 989a37098d877548e30e823d884b8917854ac5616e3dcdbbb96314f2b4b97f31 4ab3dd2890dabc6e0dd63616fa0ad6f4fa588c398037803e28f9d82fbac4fe43" }
:if ($current="7f6c082578aaa713a97d4de69a5126ebcd410080fc685551dd60adc2ba14cbe6") do={ :set params "universal-vpn-core-armv7.tar 29521920 df231390f441b26f2a93cc25d44cf60f26a0e4d82197ae4e5240b7814f982768 5c8ea6ec793c15f6cde1f2f1cb1f3ff4d1d4ea0b0cbcd9ad9a8f9706c9657eae 6a7cc95ec05929fdf48fc3645d70f9b2db6f1a5aac276f9c4d492f78662cbdfa 45eb9dd27c75488c1194cdfc845bb7e9e83bf7272e5d0f42d45b3a2451925e85 10d7bf78c7efdc00349c460da8bfc19e7d9c4c7a57e1646605fd8d97814a1a19 15905 989a37098d877548e30e823d884b8917854ac5616e3dcdbbb96314f2b4b97f31 4ab3dd2890dabc6e0dd63616fa0ad6f4fa588c398037803e28f9d82fbac4fe43" }
:if ($current="2d9a161c1476c3302e4e7ab92a2aaff43b88c6bb4d009f26227a7d0203654045") do={ :set params "universal-vpn-core-armv7.tar 29521920 df231390f441b26f2a93cc25d44cf60f26a0e4d82197ae4e5240b7814f982768 5c8ea6ec793c15f6cde1f2f1cb1f3ff4d1d4ea0b0cbcd9ad9a8f9706c9657eae 6a7cc95ec05929fdf48fc3645d70f9b2db6f1a5aac276f9c4d492f78662cbdfa 45eb9dd27c75488c1194cdfc845bb7e9e83bf7272e5d0f42d45b3a2451925e85 10d7bf78c7efdc00349c460da8bfc19e7d9c4c7a57e1646605fd8d97814a1a19 15905 989a37098d877548e30e823d884b8917854ac5616e3dcdbbb96314f2b4b97f31 4ab3dd2890dabc6e0dd63616fa0ad6f4fa588c398037803e28f9d82fbac4fe43" }
:if ($current="d4777a19c71c5102a0421e2075619cf692384b59c82baaff184ff0c576361016") do={ :set params "universal-vpn-core-armv7.tar 29521920 df231390f441b26f2a93cc25d44cf60f26a0e4d82197ae4e5240b7814f982768 5c8ea6ec793c15f6cde1f2f1cb1f3ff4d1d4ea0b0cbcd9ad9a8f9706c9657eae 6a7cc95ec05929fdf48fc3645d70f9b2db6f1a5aac276f9c4d492f78662cbdfa 45eb9dd27c75488c1194cdfc845bb7e9e83bf7272e5d0f42d45b3a2451925e85 10d7bf78c7efdc00349c460da8bfc19e7d9c4c7a57e1646605fd8d97814a1a19 15905 989a37098d877548e30e823d884b8917854ac5616e3dcdbbb96314f2b4b97f31 4ab3dd2890dabc6e0dd63616fa0ad6f4fa588c398037803e28f9d82fbac4fe43" }
:if ($current="e4eb0f6d9aea6c86b125afbb558fb4a46d5e799bd654130e4af83f2acd45253d") do={ :set params "universal-vpn-core-armv7-upx.tar 20346880 0757bffb58968d2bf9a41efed9e257caf10d07898f4062b840a304dc16a5328e c2dde851dd8c1a8e1bc86d2e9d8f069e168113b891a4afb12f8931f1268e9dd2 99ac2fa37f0413b2214e237899c2ead2f10f15d8fa69e236a07def7abe700eee 5625270620f01fea6eab476d9231563efaeaf1f2f71a5136ac762135f064e061 be794858a76bcab3cda2fdf9b491d45713d835977b877e05a365b2fd88cb0005 10944 399571659a4b6839f41c412fecb0934cf931c65bd7f99bfe3a2b831e49180012 c3a163c8bff875b33169536a3f88697507746b2c1c86e65bbf0b9f595e082ebc" }
:if ($current="d6e2294e11fc4f55e7e66c50ad1b1883bcd1c02c49664988b37bb5093809dd6b") do={ :set params "universal-vpn-core-armv7-upx.tar 20346880 0757bffb58968d2bf9a41efed9e257caf10d07898f4062b840a304dc16a5328e c2dde851dd8c1a8e1bc86d2e9d8f069e168113b891a4afb12f8931f1268e9dd2 99ac2fa37f0413b2214e237899c2ead2f10f15d8fa69e236a07def7abe700eee 5625270620f01fea6eab476d9231563efaeaf1f2f71a5136ac762135f064e061 be794858a76bcab3cda2fdf9b491d45713d835977b877e05a365b2fd88cb0005 10944 399571659a4b6839f41c412fecb0934cf931c65bd7f99bfe3a2b831e49180012 c3a163c8bff875b33169536a3f88697507746b2c1c86e65bbf0b9f595e082ebc" }
:if ($current="33be8b5345c63b4b01c996ba684300174ec62606f0ac4af098a120adfcf65b6a") do={ :set params "universal-vpn-core-armv7-upx.tar 20346880 0757bffb58968d2bf9a41efed9e257caf10d07898f4062b840a304dc16a5328e c2dde851dd8c1a8e1bc86d2e9d8f069e168113b891a4afb12f8931f1268e9dd2 99ac2fa37f0413b2214e237899c2ead2f10f15d8fa69e236a07def7abe700eee 5625270620f01fea6eab476d9231563efaeaf1f2f71a5136ac762135f064e061 be794858a76bcab3cda2fdf9b491d45713d835977b877e05a365b2fd88cb0005 10944 399571659a4b6839f41c412fecb0934cf931c65bd7f99bfe3a2b831e49180012 c3a163c8bff875b33169536a3f88697507746b2c1c86e65bbf0b9f595e082ebc" }
:if ($current="cba3d2fa2bf45d58fbc0a9943ba6ac69a3efbf1754f2415a9287e5500c0db94a") do={ :set params "universal-vpn-core-armv7-upx.tar 20346880 0757bffb58968d2bf9a41efed9e257caf10d07898f4062b840a304dc16a5328e c2dde851dd8c1a8e1bc86d2e9d8f069e168113b891a4afb12f8931f1268e9dd2 99ac2fa37f0413b2214e237899c2ead2f10f15d8fa69e236a07def7abe700eee 5625270620f01fea6eab476d9231563efaeaf1f2f71a5136ac762135f064e061 be794858a76bcab3cda2fdf9b491d45713d835977b877e05a365b2fd88cb0005 10944 399571659a4b6839f41c412fecb0934cf931c65bd7f99bfe3a2b831e49180012 c3a163c8bff875b33169536a3f88697507746b2c1c86e65bbf0b9f595e082ebc" }
:if ($current="45f42939f43d1e76c1944e749fa08d90440a89c90145d55e2bf94a69ea600ff0") do={ :set params "universal-vpn-core-arm64.tar 30187520 b7d61a4b6ba49d319330423d695f1b276a8e5404fa7f1db4a2f66be26efae754 2cf2f2d971cc4a995cad35cb3862940b049e77701ceefaa016a1b2ad11570df6 4596ee2d7ed1f6f06b1ad7537daa82ce30db24e07b85d796af18cef8ce91d9ea 9668e1d24384991cc67376ee550d3b1e4b3fd3fe3ef0c4c36fa605abb3c9b0f3 0281815d1873a3d673a1770e979c3983f2f942eb95f59b928a098ace2eae85dd 15809 05d67cb564ddad8857a1fdd2c1a14cc633f2ecc8dc1ce6ea42e3f9d07c6926d7 c99e5fee36f26035b2813cce55669bb074ab6db418baa462c3a0a98ac075694f" }
:if ($current="86435988791567646b2f18f27d260ba307562bd3c9784b8ed0cdea5054020401") do={ :set params "universal-vpn-core-arm64.tar 30187520 b7d61a4b6ba49d319330423d695f1b276a8e5404fa7f1db4a2f66be26efae754 2cf2f2d971cc4a995cad35cb3862940b049e77701ceefaa016a1b2ad11570df6 4596ee2d7ed1f6f06b1ad7537daa82ce30db24e07b85d796af18cef8ce91d9ea 9668e1d24384991cc67376ee550d3b1e4b3fd3fe3ef0c4c36fa605abb3c9b0f3 0281815d1873a3d673a1770e979c3983f2f942eb95f59b928a098ace2eae85dd 15809 05d67cb564ddad8857a1fdd2c1a14cc633f2ecc8dc1ce6ea42e3f9d07c6926d7 c99e5fee36f26035b2813cce55669bb074ab6db418baa462c3a0a98ac075694f" }
:if ($current="0f59edc7399eb73772c8f8cdde79012459d4d60901a4fc5c12856d4c13b08359") do={ :set params "universal-vpn-core-arm64.tar 30187520 b7d61a4b6ba49d319330423d695f1b276a8e5404fa7f1db4a2f66be26efae754 2cf2f2d971cc4a995cad35cb3862940b049e77701ceefaa016a1b2ad11570df6 4596ee2d7ed1f6f06b1ad7537daa82ce30db24e07b85d796af18cef8ce91d9ea 9668e1d24384991cc67376ee550d3b1e4b3fd3fe3ef0c4c36fa605abb3c9b0f3 0281815d1873a3d673a1770e979c3983f2f942eb95f59b928a098ace2eae85dd 15809 05d67cb564ddad8857a1fdd2c1a14cc633f2ecc8dc1ce6ea42e3f9d07c6926d7 c99e5fee36f26035b2813cce55669bb074ab6db418baa462c3a0a98ac075694f" }
:if ($current="19b5738112bf4e64c3029b3f3f4afb5a36260cc08ae478eb60dce08ae75bef51") do={ :set params "universal-vpn-core-arm64.tar 30187520 b7d61a4b6ba49d319330423d695f1b276a8e5404fa7f1db4a2f66be26efae754 2cf2f2d971cc4a995cad35cb3862940b049e77701ceefaa016a1b2ad11570df6 4596ee2d7ed1f6f06b1ad7537daa82ce30db24e07b85d796af18cef8ce91d9ea 9668e1d24384991cc67376ee550d3b1e4b3fd3fe3ef0c4c36fa605abb3c9b0f3 0281815d1873a3d673a1770e979c3983f2f942eb95f59b928a098ace2eae85dd 15809 05d67cb564ddad8857a1fdd2c1a14cc633f2ecc8dc1ce6ea42e3f9d07c6926d7 c99e5fee36f26035b2813cce55669bb074ab6db418baa462c3a0a98ac075694f" }
:if ($current="580239efcfcde773b410666efb46e88d7b23e863b6f0c14aed5cd9f0cecf3f17") do={ :set params "universal-vpn-core-arm64-upx.tar 21913600 40d7afbe65fa951212597eee6506a8c4bfceefb35e6ce929c5eb0b81c2caf406 ea6b7497607a349b6fa7d454f27510189ea50797f0f2415b24c61f1efd4d55a2 615fa3f05800aa1895ba77a23bdffb58094992a36e4eeb78786a13bad61ba6b9 8d60ddee20d18e51527d3371e90603eac820e279f7c78b0b08ff914e5265a2b0 e1ff16dfbdbbf23d4205abd0b18833d9267e3cc272a80485f6a765d38faa8d26 10958 b7a2edba0a89b02a4c2262c12aba6896b4938603d29d88c9aaa2c915c2cb8d2f c9776e5ad7c364c63a5efd4af93242d09e0bb63d31c50ad020750b5a820b8d52" }
:if ($current="b6f86b21bf2068236e58cc291244154ad670543ff429afde1caa9237e80de65b") do={ :set params "universal-vpn-core-arm64-upx.tar 21913600 40d7afbe65fa951212597eee6506a8c4bfceefb35e6ce929c5eb0b81c2caf406 ea6b7497607a349b6fa7d454f27510189ea50797f0f2415b24c61f1efd4d55a2 615fa3f05800aa1895ba77a23bdffb58094992a36e4eeb78786a13bad61ba6b9 8d60ddee20d18e51527d3371e90603eac820e279f7c78b0b08ff914e5265a2b0 e1ff16dfbdbbf23d4205abd0b18833d9267e3cc272a80485f6a765d38faa8d26 10958 b7a2edba0a89b02a4c2262c12aba6896b4938603d29d88c9aaa2c915c2cb8d2f c9776e5ad7c364c63a5efd4af93242d09e0bb63d31c50ad020750b5a820b8d52" }
:if ($current="cbcb6b63efdc40c6c0d08b29be1169cfe0e1dd698200c5f4ccf1acad645525e8") do={ :set params "universal-vpn-core-arm64-upx.tar 21913600 40d7afbe65fa951212597eee6506a8c4bfceefb35e6ce929c5eb0b81c2caf406 ea6b7497607a349b6fa7d454f27510189ea50797f0f2415b24c61f1efd4d55a2 615fa3f05800aa1895ba77a23bdffb58094992a36e4eeb78786a13bad61ba6b9 8d60ddee20d18e51527d3371e90603eac820e279f7c78b0b08ff914e5265a2b0 e1ff16dfbdbbf23d4205abd0b18833d9267e3cc272a80485f6a765d38faa8d26 10958 b7a2edba0a89b02a4c2262c12aba6896b4938603d29d88c9aaa2c915c2cb8d2f c9776e5ad7c364c63a5efd4af93242d09e0bb63d31c50ad020750b5a820b8d52" }
:if ($current="98e51846595aee591fb42a9a12a7ed2a782d58c346b902a8bb856884b137da54") do={ :set params "universal-vpn-core-arm64-upx.tar 21913600 40d7afbe65fa951212597eee6506a8c4bfceefb35e6ce929c5eb0b81c2caf406 ea6b7497607a349b6fa7d454f27510189ea50797f0f2415b24c61f1efd4d55a2 615fa3f05800aa1895ba77a23bdffb58094992a36e4eeb78786a13bad61ba6b9 8d60ddee20d18e51527d3371e90603eac820e279f7c78b0b08ff914e5265a2b0 e1ff16dfbdbbf23d4205abd0b18833d9267e3cc272a80485f6a765d38faa8d26 10958 b7a2edba0a89b02a4c2262c12aba6896b4938603d29d88c9aaa2c915c2cb8d2f c9776e5ad7c364c63a5efd4af93242d09e0bb63d31c50ad020750b5a820b8d52" }
:if ([:len $params]=0) do={ :error "Expected an official 0.77b, 0.8b, 0.81b or 0.82b image with stock 0.8b, 0.81b or 0.82b components" }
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
:set program ($program . "  test \"\$(hash /mihomo)\" = \"\$1\" || fail \"Expected the original 0.8b, 0.81b or 0.82b Mihomo\"\n")
:set program ($program . "  current=\$(hash /usr/local/bin/uvpnc-lab)\n")
:set program ($program . "  test \"\$current\" = \"\$2\" || test \"\$current\" = \"\$3\" || test \"\$current\" = \"\$4\" || fail \"Expected a stock 0.8b, 0.81b or 0.82b panel\"\n")
:set program ($program . "}\n")
:set program ($program . "space() {\n")
:set program ($program . "  need=\$2\n")
:set program ($program . "  set -- \$(df -Pk \"\$1\" | tail -1)\n")
:set program ($program . "  test \"\$4\" -gt \"\$need\" || fail \"Not enough space\"\n")
:set program ($program . "}\n")
:set program ($program . "exec 9<.\n")
:set program ($program . "flock -n 9 || fail \"Preparation already running\"\n")
:set program ($program . "idle \"\$5\" \"\$6\" \"\$9\" \"\${10}\"\n")
:set program ($program . "for f in panel.next panel.next.sha256; do\n")
:set program ($program . "  test ! -L \"\$f\" || fail \"Unsafe update path\"\n")
:set program ($program . "done\n")
:set program ($program . "if test -e panel.next.sha256; then\n")
:set program ($program . "  test -f panel.next && test -f panel.next.sha256 && test \"\$(cat panel.next.sha256)\" = \"\$7\" || fail \"Different or incomplete update\"\n")
:set program ($program . "fi\n")
:set program ($program . "tmp=\$(mktemp -d ./stage083.XXXXXXXX)\n")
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
:set program ($program . "  arc=\$(mktemp /dev/shm/uv083.XXXXXXXX)\n")
:set program ($program . "  echo \"Downloading \$1 to RAM\"\n")
:set program ($program . "  wget -q -T 100 -Y off -O - \"https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.83b/\$1\" | head -c \"\$(( \$2 + 1 ))\" > \"\$arc\" || fail \"GitHub download failed\"\n")
:set program ($program . "  test \"\$(wc -c < \"\$arc\")\" -eq \"\$2\" && test \"\$(hash \"\$arc\")\" = \"\$3\" || fail \"Invalid archive\"\n")
:set program ($program . "  tar -xOf \"\$arc\" \"blobs/sha256/\$4\" | tar -xzf - -C \"\$tmp\" usr/local/bin/uvpnc-lab || fail \"Cannot read OCI layer\"\n")
:set program ($program . "  test \"\$(hash \"\$tmp/usr/local/bin/uvpnc-lab\")\" = \"\$7\" || fail \"Invalid panel\"\n")
:set program ($program . "  idle \"\$5\" \"\$6\" \"\$9\" \"\${10}\"\n")
:set program ($program . "  chmod 755 \"\$tmp/usr/local/bin/uvpnc-lab\"\n")
:set program ($program . "  ln \"\$tmp/usr/local/bin/uvpnc-lab\" panel.next\n")
:set program ($program . "fi\n")
:set program ($program . "if test ! -e panel.next.sha256; then\n")
:set program ($program . "  printf \"%s\" \"\$7\" > \"\$tmp/pin\"\n")
:set program ($program . "  ln \"\$tmp/pin\" panel.next.sha256\n")
:set program ($program . "fi\n")
:set program ($program . "sync\n")
:set program ($program . "echo \"Ready. SHA-256 \$(echo \"\$7\" | cut -c1-12)\"\n")
:set program ($program . "if test \"\$current\" != \"\$6\"; then\n")
:set program ($program . "  echo \"Components > Panel > Prepared build > Install.\"\n")
:set program ($program . "else\n")
:set program ($program . "  echo \"Components > Local updates > Check builds > Panel > Install.\"\n")
:set program ($program . "fi\n")
:put "Preparing the 0.83b panel. Keep this terminal open until Ready."
:if ([:len [/container find where name="universal-vpn-core" and interface="uvpn-main-veth" and image-id=$current and running=yes]]!=1) do={ :error "Container changed" }
/container shell $c cmd=("/bin/sh -c '" . $program . "' prepare " . $params)
}
