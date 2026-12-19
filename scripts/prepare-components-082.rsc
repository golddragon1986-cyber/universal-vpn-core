{
# Universal VPN Core 0.82b. Prepare the panel only, activation is performed in Components.
:local c [/container find where name="universal-vpn-core" and interface="uvpn-main-veth" and running=yes]
:if ([:len $c]!=1) do={ :error "Expected one running universal-vpn-core container" }
:local current [/container get $c image-id]
:local params ""
# TAR, bytes, SHA-256, layer, core, 0.8b panel, incoming panel, free KiB, 0.81b panel
:if ($current="7ac5de5217b066072ef38fd21b0e269eea26cdf55d8b9b5a2d64dc9cd4571566") do={ :set params "universal-vpn-core-armv7.tar 29480960 a06d3632ed7549c3848c8588c339a0b9e1d08feae2077d67b0356e0a7860256c 7966a4cf29d743006e57b63f2ce4b4f217871d4d6cfaab9161f8df2d6031dc0f 6a7cc95ec05929fdf48fc3645d70f9b2db6f1a5aac276f9c4d492f78662cbdfa 45eb9dd27c75488c1194cdfc845bb7e9e83bf7272e5d0f42d45b3a2451925e85 4ab3dd2890dabc6e0dd63616fa0ad6f4fa588c398037803e28f9d82fbac4fe43 9676 989a37098d877548e30e823d884b8917854ac5616e3dcdbbb96314f2b4b97f31" }
:if ($current="7f6c082578aaa713a97d4de69a5126ebcd410080fc685551dd60adc2ba14cbe6") do={ :set params "universal-vpn-core-armv7.tar 29480960 a06d3632ed7549c3848c8588c339a0b9e1d08feae2077d67b0356e0a7860256c 7966a4cf29d743006e57b63f2ce4b4f217871d4d6cfaab9161f8df2d6031dc0f 6a7cc95ec05929fdf48fc3645d70f9b2db6f1a5aac276f9c4d492f78662cbdfa 45eb9dd27c75488c1194cdfc845bb7e9e83bf7272e5d0f42d45b3a2451925e85 4ab3dd2890dabc6e0dd63616fa0ad6f4fa588c398037803e28f9d82fbac4fe43 9676 989a37098d877548e30e823d884b8917854ac5616e3dcdbbb96314f2b4b97f31" }
:if ($current="d4777a19c71c5102a0421e2075619cf692384b59c82baaff184ff0c576361016") do={ :set params "universal-vpn-core-armv7.tar 29480960 a06d3632ed7549c3848c8588c339a0b9e1d08feae2077d67b0356e0a7860256c 7966a4cf29d743006e57b63f2ce4b4f217871d4d6cfaab9161f8df2d6031dc0f 6a7cc95ec05929fdf48fc3645d70f9b2db6f1a5aac276f9c4d492f78662cbdfa 45eb9dd27c75488c1194cdfc845bb7e9e83bf7272e5d0f42d45b3a2451925e85 4ab3dd2890dabc6e0dd63616fa0ad6f4fa588c398037803e28f9d82fbac4fe43 9676 989a37098d877548e30e823d884b8917854ac5616e3dcdbbb96314f2b4b97f31" }
:if ($current="e4eb0f6d9aea6c86b125afbb558fb4a46d5e799bd654130e4af83f2acd45253d") do={ :set params "universal-vpn-core-armv7-upx.tar 20316160 47e1472c85fb521b478503e2b64d26eca734f8689fef3b3abe8ec0971cfea15e 9a8e94319d717afbc9c8bd0b1c7cda52808b31298c24450eed961e5df72e117e 99ac2fa37f0413b2214e237899c2ead2f10f15d8fa69e236a07def7abe700eee 5625270620f01fea6eab476d9231563efaeaf1f2f71a5136ac762135f064e061 c3a163c8bff875b33169536a3f88697507746b2c1c86e65bbf0b9f595e082ebc 4773 399571659a4b6839f41c412fecb0934cf931c65bd7f99bfe3a2b831e49180012" }
:if ($current="d6e2294e11fc4f55e7e66c50ad1b1883bcd1c02c49664988b37bb5093809dd6b") do={ :set params "universal-vpn-core-armv7-upx.tar 20316160 47e1472c85fb521b478503e2b64d26eca734f8689fef3b3abe8ec0971cfea15e 9a8e94319d717afbc9c8bd0b1c7cda52808b31298c24450eed961e5df72e117e 99ac2fa37f0413b2214e237899c2ead2f10f15d8fa69e236a07def7abe700eee 5625270620f01fea6eab476d9231563efaeaf1f2f71a5136ac762135f064e061 c3a163c8bff875b33169536a3f88697507746b2c1c86e65bbf0b9f595e082ebc 4773 399571659a4b6839f41c412fecb0934cf931c65bd7f99bfe3a2b831e49180012" }
:if ($current="cba3d2fa2bf45d58fbc0a9943ba6ac69a3efbf1754f2415a9287e5500c0db94a") do={ :set params "universal-vpn-core-armv7-upx.tar 20316160 47e1472c85fb521b478503e2b64d26eca734f8689fef3b3abe8ec0971cfea15e 9a8e94319d717afbc9c8bd0b1c7cda52808b31298c24450eed961e5df72e117e 99ac2fa37f0413b2214e237899c2ead2f10f15d8fa69e236a07def7abe700eee 5625270620f01fea6eab476d9231563efaeaf1f2f71a5136ac762135f064e061 c3a163c8bff875b33169536a3f88697507746b2c1c86e65bbf0b9f595e082ebc 4773 399571659a4b6839f41c412fecb0934cf931c65bd7f99bfe3a2b831e49180012" }
:if ($current="45f42939f43d1e76c1944e749fa08d90440a89c90145d55e2bf94a69ea600ff0") do={ :set params "universal-vpn-core-arm64.tar 30146560 9a8e1242e32a9b0014d65ae3bb45b819a3d03bed0fde948a70e8843c072899d0 2d18a702287757731299376c850c577fe8c982efe004ace455da3ed06b55f6db 4596ee2d7ed1f6f06b1ad7537daa82ce30db24e07b85d796af18cef8ce91d9ea 9668e1d24384991cc67376ee550d3b1e4b3fd3fe3ef0c4c36fa605abb3c9b0f3 c99e5fee36f26035b2813cce55669bb074ab6db418baa462c3a0a98ac075694f 9585 05d67cb564ddad8857a1fdd2c1a14cc633f2ecc8dc1ce6ea42e3f9d07c6926d7" }
:if ($current="86435988791567646b2f18f27d260ba307562bd3c9784b8ed0cdea5054020401") do={ :set params "universal-vpn-core-arm64.tar 30146560 9a8e1242e32a9b0014d65ae3bb45b819a3d03bed0fde948a70e8843c072899d0 2d18a702287757731299376c850c577fe8c982efe004ace455da3ed06b55f6db 4596ee2d7ed1f6f06b1ad7537daa82ce30db24e07b85d796af18cef8ce91d9ea 9668e1d24384991cc67376ee550d3b1e4b3fd3fe3ef0c4c36fa605abb3c9b0f3 c99e5fee36f26035b2813cce55669bb074ab6db418baa462c3a0a98ac075694f 9585 05d67cb564ddad8857a1fdd2c1a14cc633f2ecc8dc1ce6ea42e3f9d07c6926d7" }
:if ($current="19b5738112bf4e64c3029b3f3f4afb5a36260cc08ae478eb60dce08ae75bef51") do={ :set params "universal-vpn-core-arm64.tar 30146560 9a8e1242e32a9b0014d65ae3bb45b819a3d03bed0fde948a70e8843c072899d0 2d18a702287757731299376c850c577fe8c982efe004ace455da3ed06b55f6db 4596ee2d7ed1f6f06b1ad7537daa82ce30db24e07b85d796af18cef8ce91d9ea 9668e1d24384991cc67376ee550d3b1e4b3fd3fe3ef0c4c36fa605abb3c9b0f3 c99e5fee36f26035b2813cce55669bb074ab6db418baa462c3a0a98ac075694f 9585 05d67cb564ddad8857a1fdd2c1a14cc633f2ecc8dc1ce6ea42e3f9d07c6926d7" }
:if ($current="580239efcfcde773b410666efb46e88d7b23e863b6f0c14aed5cd9f0cecf3f17") do={ :set params "universal-vpn-core-arm64-upx.tar 21882880 8c4fecfafa5115af9441143080b97a54310f16486efb06f2d6808002fa8f4236 1a1e82f3b786a76dd3b2954d76e219846561bddcf6161810230018ff0872bf09 615fa3f05800aa1895ba77a23bdffb58094992a36e4eeb78786a13bad61ba6b9 8d60ddee20d18e51527d3371e90603eac820e279f7c78b0b08ff914e5265a2b0 c9776e5ad7c364c63a5efd4af93242d09e0bb63d31c50ad020750b5a820b8d52 4788 b7a2edba0a89b02a4c2262c12aba6896b4938603d29d88c9aaa2c915c2cb8d2f" }
:if ($current="b6f86b21bf2068236e58cc291244154ad670543ff429afde1caa9237e80de65b") do={ :set params "universal-vpn-core-arm64-upx.tar 21882880 8c4fecfafa5115af9441143080b97a54310f16486efb06f2d6808002fa8f4236 1a1e82f3b786a76dd3b2954d76e219846561bddcf6161810230018ff0872bf09 615fa3f05800aa1895ba77a23bdffb58094992a36e4eeb78786a13bad61ba6b9 8d60ddee20d18e51527d3371e90603eac820e279f7c78b0b08ff914e5265a2b0 c9776e5ad7c364c63a5efd4af93242d09e0bb63d31c50ad020750b5a820b8d52 4788 b7a2edba0a89b02a4c2262c12aba6896b4938603d29d88c9aaa2c915c2cb8d2f" }
:if ($current="98e51846595aee591fb42a9a12a7ed2a782d58c346b902a8bb856884b137da54") do={ :set params "universal-vpn-core-arm64-upx.tar 21882880 8c4fecfafa5115af9441143080b97a54310f16486efb06f2d6808002fa8f4236 1a1e82f3b786a76dd3b2954d76e219846561bddcf6161810230018ff0872bf09 615fa3f05800aa1895ba77a23bdffb58094992a36e4eeb78786a13bad61ba6b9 8d60ddee20d18e51527d3371e90603eac820e279f7c78b0b08ff914e5265a2b0 c9776e5ad7c364c63a5efd4af93242d09e0bb63d31c50ad020750b5a820b8d52 4788 b7a2edba0a89b02a4c2262c12aba6896b4938603d29d88c9aaa2c915c2cb8d2f" }
:if ([:len $params]=0) do={ :error "Expected an official 0.77b, 0.8b or 0.81b image with stock 0.8b or 0.81b components" }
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
:set program ($program . "  test \"\$(hash /mihomo)\" = \"\$1\" || fail \"Expected the original 0.8b or 0.81b Mihomo\"\n")
:set program ($program . "  current=\$(hash /usr/local/bin/uvpnc-lab)\n")
:set program ($program . "  test \"\$current\" = \"\$2\" || test \"\$current\" = \"\$3\" || fail \"Expected a stock 0.8b or 0.81b panel\"\n")
:set program ($program . "}\n")
:set program ($program . "space() {\n")
:set program ($program . "  need=\$2\n")
:set program ($program . "  set -- \$(df -Pk \"\$1\" | tail -1)\n")
:set program ($program . "  test \"\$4\" -gt \"\$need\" || fail \"Not enough space\"\n")
:set program ($program . "}\n")
:set program ($program . "exec 9<.\n")
:set program ($program . "flock -n 9 || fail \"Preparation already running\"\n")
:set program ($program . "idle \"\$5\" \"\$6\" \"\$9\"\n")
:set program ($program . "for f in panel.next panel.next.sha256; do\n")
:set program ($program . "  test ! -L \"\$f\" || fail \"Unsafe update path\"\n")
:set program ($program . "done\n")
:set program ($program . "if test -e panel.next.sha256; then\n")
:set program ($program . "  test -f panel.next && test -f panel.next.sha256 && test \"\$(cat panel.next.sha256)\" = \"\$7\" || fail \"Different or incomplete update\"\n")
:set program ($program . "fi\n")
:set program ($program . "tmp=\$(mktemp -d ./stage082.XXXXXXXX)\n")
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
:set program ($program . "  arc=\$(mktemp /dev/shm/uv082.XXXXXXXX)\n")
:set program ($program . "  echo \"Downloading \$1 to RAM\"\n")
:set program ($program . "  wget -q -T 100 -Y off -O - \"https://github.com/golddragon1986-cyber/universal-vpn-core/releases/download/v0.82b/\$1\" | head -c \"\$(( \$2 + 1 ))\" > \"\$arc\" || fail \"GitHub download failed\"\n")
:set program ($program . "  test \"\$(wc -c < \"\$arc\")\" -eq \"\$2\" && test \"\$(hash \"\$arc\")\" = \"\$3\" || fail \"Invalid archive\"\n")
:set program ($program . "  tar -xOf \"\$arc\" \"blobs/sha256/\$4\" | tar -xzf - -C \"\$tmp\" usr/local/bin/uvpnc-lab || fail \"Cannot read OCI layer\"\n")
:set program ($program . "  test \"\$(hash \"\$tmp/usr/local/bin/uvpnc-lab\")\" = \"\$7\" || fail \"Invalid panel\"\n")
:set program ($program . "  idle \"\$5\" \"\$6\" \"\$9\"\n")
:set program ($program . "  chmod 755 \"\$tmp/usr/local/bin/uvpnc-lab\"\n")
:set program ($program . "  ln \"\$tmp/usr/local/bin/uvpnc-lab\" panel.next\n")
:set program ($program . "fi\n")
:set program ($program . "if test ! -e panel.next.sha256; then\n")
:set program ($program . "  printf \"%s\" \"\$7\" > \"\$tmp/pin\"\n")
:set program ($program . "  ln \"\$tmp/pin\" panel.next.sha256\n")
:set program ($program . "fi\n")
:set program ($program . "sync\n")
:set program ($program . "echo \"Ready. SHA-256 \$(echo \"\$7\" | cut -c1-12)\"\n")
:set program ($program . "if test \"\$current\" = \"\$9\"; then\n")
:set program ($program . "  echo \"Components > Panel > Prepared build > Install.\"\n")
:set program ($program . "else\n")
:set program ($program . "  echo \"Components > Local updates > Check builds > Panel > Install.\"\n")
:set program ($program . "fi\n")
:put "Preparing the 0.82b panel. Keep this terminal open until Ready."
:if ([:len [/container find where name="universal-vpn-core" and interface="uvpn-main-veth" and image-id=$current and running=yes]]!=1) do={ :error "Container changed" }
/container shell $c cmd=("/bin/sh -c '" . $program . "' prepare " . $params)
}
