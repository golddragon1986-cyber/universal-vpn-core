{

:global uvpnMenuTarget
:global uvpnMenuConfirm
:local uxWant [:tostr $uvpnMenuTarget]
:local uxConsent [:tostr $uvpnMenuConfirm]
:set uvpnMenuTarget
:set uvpnMenuConfirm
:local uxJob [:rndstr length=32 from="0123456789abcdef"]
:local uxOriginalSet [/container find where name="universal-vpn-core" and interface="uvpn-main-veth" and running=yes]
:if ([:len $uxOriginalSet]!=1) do={:error "Expected a running UvpnC installation"}
:local uxOld [/container get $uxOriginalSet image-id]
:local uxArch [/system resource get architecture-name]
:if ($uxArch="x86" || $uxArch="i386" || $uxArch="i686") do={:set uxArch "386"}
:if ($uxArch="x86_64" || $uxArch="x86-64") do={:set uxArch "amd64"}
:local uxNew ""
:local uxFrom ""
:local uxImage ""
:local uxNeed 0
:local uxLaunch 0
:local uxPayload 0
:local uxTargetBlocks 0
:local uxPinned false
:local uxTarName ""
:local uxTarHash ""
:local uxTarSize 0
:local uxVariant ""
:local uxTarget ""
:if ($uxOld="25c7c4bb902bc2d7ac87b2f166e7898317dec914442d54eb354dcf60ddf4e20a" && $uxArch="arm64") do={:set uxFrom "0.93b"; :set uxVariant "arm64"}
:if ($uxOld="eb1d9dc176a46094648c12acd0a59641b5ea48f0fa51616241e62e0a04d3b1ea" && $uxArch="arm64") do={:set uxFrom "0.93b"; :set uxVariant "arm64-upx"}
:if ($uxOld="29032a19b652a349ed7f4c4007e6c0678c9c43fd48afbc3ab8809c737bfef192" && $uxArch="arm") do={:set uxFrom "0.93b"; :set uxVariant "armv7"}
:if ($uxOld="b0f674fc2773ed40daedf82f393d2afcca5f7e05a8fefaf9f68ea5d6ba21623f" && $uxArch="arm") do={:set uxFrom "0.93b"; :set uxVariant "armv7-upx"}
:if ($uxOld="1bcc292df101868a683c793aefefb17f3ce6394799426e3e27401ce1cb8f45db" && $uxArch="amd64") do={:set uxFrom "0.93b"; :set uxVariant "amd64"}
:if ($uxOld="54ad99863cff0512e334625f73a83d52d948f1a62b0eba6b75cd621dce86582c" && $uxArch="amd64") do={:set uxFrom "0.93b"; :set uxVariant "amd64-upx"}
:if ($uxOld="e3d9450d953bf01b3ecb67183085e920203deed97bb36e503eb43126e69c3f06" && $uxArch="386") do={:set uxFrom "0.93b"; :set uxVariant "386"}
:if ($uxOld="2940f290d793e4888f112c30f33aa04845378e299adf43b483e31198b8cd50d4" && $uxArch="386") do={:set uxFrom "0.93b"; :set uxVariant "386-upx"}
:if ($uxOld="e22035031223fefb37f90b60dbe33323d39ff9cde011757fac597d5edbf60546" && $uxArch="arm64") do={:set uxFrom "0.92b"; :set uxVariant "arm64"}
:if ($uxOld="e298f4c239d74b822181ecf7f1fffdf30917412663c7bed7487f7f11934454e4" && $uxArch="arm64") do={:set uxFrom "0.92b"; :set uxVariant "arm64-upx"}
:if ($uxOld="f0e11e68a0c28ec3e2b49b04cdeb24b9c721e6cb430773be099f71626699575b" && $uxArch="arm") do={:set uxFrom "0.92b"; :set uxVariant "armv7"}
:if ($uxOld="87bb7a5a9624f30444f4b2f506f96903994df6dc2cb3080c3fabb00c50badb3b" && $uxArch="arm") do={:set uxFrom "0.92b"; :set uxVariant "armv7-upx"}
:if ($uxOld="f086ac29275ae4b315f05e062a48ec40109d1239080fe6f1255534faf9ffc45c" && $uxArch="amd64") do={:set uxFrom "0.92b"; :set uxVariant "amd64"}
:if ($uxOld="74391653f20d44af4067921e5657174a85e84757423317f55f3f12e9778046a3" && $uxArch="amd64") do={:set uxFrom "0.92b"; :set uxVariant "amd64-upx"}
:if ($uxOld="2edf86fb6764e7014e3fe32c0696c006e1346360c5ad783443819283c117e0aa" && $uxArch="386") do={:set uxFrom "0.92b"; :set uxVariant "386"}
:if ($uxOld="4257ac9a68bc7af543efe40732eb32c9f2f086ebdd44c2c3f19fdaef58373919" && $uxArch="386") do={:set uxFrom "0.92b"; :set uxVariant "386-upx"}
:if ($uxOld="a218b6929e3de2ff0c7127233a189b2c138a00eeeed69d9b978b3309582a9b7c" && $uxArch="arm64") do={:set uxFrom "0.91b"; :set uxVariant "arm64"}
:if ($uxOld="5e5c242850f85705143ea78b6590a0135c571c22ba963ae183fdfdbed968861f" && $uxArch="arm64") do={:set uxFrom "0.91b"; :set uxVariant "arm64-upx"}
:if ($uxOld="e34343fbf1ad9010475b9239fe2690729504de56de5f4922c8f35044d2128b28" && $uxArch="arm") do={:set uxFrom "0.91b"; :set uxVariant "armv7"}
:if ($uxOld="c9c418f47ff93245bb8bfd49b57dfa97e2c8ac46f0b91e154d39ac7180f27518" && $uxArch="arm") do={:set uxFrom "0.91b"; :set uxVariant "armv7-upx"}
:if ($uxOld="2670585588bb27836e7b19b708c447b347ba1183630f1f177b3d3549ceb70c54" && $uxArch="amd64") do={:set uxFrom "0.91b"; :set uxVariant "amd64"}
:if ($uxOld="5d7d39a151ab1927d4d1729a4933dc371286a127458c04b5ecb52109be5c1252" && $uxArch="amd64") do={:set uxFrom "0.91b"; :set uxVariant "amd64-upx"}
:if ($uxOld="b6ec0f296d9e64f53d3bf8e5c5f7d0884cb6f856acee3fbdb5eb365a9170af69" && $uxArch="386") do={:set uxFrom "0.91b"; :set uxVariant "386"}
:if ($uxOld="750bbf1ffa894409eecb4467513344f04f101a9b0c3ebecf9822edea3462fcbb" && $uxArch="386") do={:set uxFrom "0.91b"; :set uxVariant "386-upx"}
:if ($uxOld="0769ddfcb60f33badb76c4050a1de59958156b1470ccce67dd884c63bfe14e14" && $uxArch="arm64") do={:set uxFrom "0.9b"; :set uxVariant "arm64"}
:if ($uxOld="de205bb0e939726242fac5d6adf428feb8e77528b0d9204904694fbb20beef35" && $uxArch="arm64") do={:set uxFrom "0.9b"; :set uxVariant "arm64-upx"}
:if ($uxOld="19425c74246e333bd5ca78d54066827195fcbc3f9d8ec4a64f4f68829bbf482c" && $uxArch="arm") do={:set uxFrom "0.9b"; :set uxVariant "armv7"}
:if ($uxOld="66637ec2f055bec8320633bfba5fe67a14ee62a2b0452dc105b2b6a53c8caaf4" && $uxArch="arm") do={:set uxFrom "0.9b"; :set uxVariant "armv7-upx"}
:if ([:len $uxFrom]=0) do={:error "Unknown UvpnC image ID or architecture"}
:put ("Installed image " . $uxFrom . " " . $uxVariant . " | available releases")
:if ($uxVariant="arm64" && ($uxFrom="0.92b" || $uxFrom="0.91b" || $uxFrom="0.9b")) do={
    :put "  0.93b"
    :if ($uxWant="0.93b") do={
        :set uxTarget "0.93b"
        :set uxNew "25c7c4bb902bc2d7ac87b2f166e7898317dec914442d54eb354dcf60ddf4e20a"
        :set uxPayload 72856128
        :set uxTargetBlocks 75612160
        :set uxTarHash "sha256:b07197bca9315e8a7c7bc1abf2330dca47522684d0cb1c5bb5fad5588b270e25"
        :set uxTarSize 27576320
        :set uxLaunch 0
    }
}
:if ($uxVariant="arm64-upx" && ($uxFrom="0.92b" || $uxFrom="0.91b" || $uxFrom="0.9b")) do={
    :put "  0.93b"
    :if ($uxWant="0.93b") do={
        :set uxTarget "0.93b"
        :set uxNew "eb1d9dc176a46094648c12acd0a59641b5ea48f0fa51616241e62e0a04d3b1ea"
        :set uxPayload 28631092
        :set uxTargetBlocks 31387648
        :set uxTarHash "sha256:a574fe682f4b6a89b1b3a27e66edcd2e673bc3f572d4b5649e9a78ad9a6473f7"
        :set uxTarSize 20203520
        :set uxLaunch 125829120
    }
}
:if ($uxVariant="armv7" && ($uxFrom="0.92b" || $uxFrom="0.91b" || $uxFrom="0.9b")) do={
    :put "  0.93b"
    :if ($uxWant="0.93b") do={
        :set uxTarget "0.93b"
        :set uxNew "29032a19b652a349ed7f4c4007e6c0678c9c43fd48afbc3ab8809c737bfef192"
        :set uxPayload 67990999
        :set uxTargetBlocks 70852608
        :set uxTarHash "sha256:442b13edcb7021607789bbe591b7dab243ad592cb50c34ec6caadaf2ec3e02c4"
        :set uxTarSize 26839040
        :set uxLaunch 0
    }
}
:if ($uxVariant="armv7-upx" && ($uxFrom="0.92b" || $uxFrom="0.91b" || $uxFrom="0.9b")) do={
    :put "  0.93b"
    :if ($uxWant="0.93b") do={
        :set uxTarget "0.93b"
        :set uxNew "b0f674fc2773ed40daedf82f393d2afcca5f7e05a8fefaf9f68ea5d6ba21623f"
        :set uxPayload 23259919
        :set uxTargetBlocks 26120192
        :set uxTarHash "sha256:2b14b8a70e44124f7bf81c313f9b1baa2e5a731ea245bbbc42eda4bec5e2c4fa"
        :set uxTarSize 18688000
        :set uxLaunch 104857600
    }
}
:if ($uxVariant="amd64" && ($uxFrom="0.92b" || $uxFrom="0.91b" || $uxFrom="0.9b")) do={
    :put "  0.93b"
    :if ($uxWant="0.93b") do={
        :set uxTarget "0.93b"
        :set uxNew "1bcc292df101868a683c793aefefb17f3ce6394799426e3e27401ce1cb8f45db"
        :set uxPayload 79137217
        :set uxTargetBlocks 81915904
        :set uxTarHash "sha256:27d72ff5399347ce1502e8c512af899188bb3e7a51bea751472c238111841c52"
        :set uxTarSize 29214720
        :set uxLaunch 0
    }
}
:if ($uxVariant="amd64-upx" && ($uxFrom="0.92b" || $uxFrom="0.91b" || $uxFrom="0.9b")) do={
    :put "  0.93b"
    :if ($uxWant="0.93b") do={
        :set uxTarget "0.93b"
        :set uxNew "54ad99863cff0512e334625f73a83d52d948f1a62b0eba6b75cd621dce86582c"
        :set uxPayload 31061277
        :set uxTargetBlocks 33832960
        :set uxTarHash "sha256:b228e1f433f92b5093b921d24713e9a46824a665b634c2821fcac702b5f18cf1"
        :set uxTarSize 22548480
        :set uxLaunch 268435456
    }
}
:if ($uxVariant="386" && ($uxFrom="0.92b" || $uxFrom="0.91b" || $uxFrom="0.9b")) do={
    :put "  0.93b"
    :if ($uxWant="0.93b") do={
        :set uxTarget "0.93b"
        :set uxNew "e3d9450d953bf01b3ecb67183085e920203deed97bb36e503eb43126e69c3f06"
        :set uxPayload 71648968
        :set uxTargetBlocks 74502144
        :set uxTarHash "sha256:51ffb9f16173fd08b34eae402027dd2180d907dc07b08749e7be739fc720f0fe"
        :set uxTarSize 27668480
        :set uxLaunch 0
    }
}
:if ($uxVariant="386-upx" && ($uxFrom="0.92b" || $uxFrom="0.91b" || $uxFrom="0.9b")) do={
    :put "  0.93b"
    :if ($uxWant="0.93b") do={
        :set uxTarget "0.93b"
        :set uxNew "2940f290d793e4888f112c30f33aa04845378e299adf43b483e31198b8cd50d4"
        :set uxPayload 28435200
        :set uxTargetBlocks 31285248
        :set uxTarHash "sha256:2a24a0a13a27292a2227ae466a806f8e2e53aaba21973ab118b18950d3baf645"
        :set uxTarSize 21258240
        :set uxLaunch 268435456
    }
}
:if ($uxVariant="arm64" && ($uxFrom="0.93b" || $uxFrom="0.91b" || $uxFrom="0.9b")) do={
    :put "  0.92b"
    :if ($uxWant="0.92b") do={
        :set uxTarget "0.92b"
        :set uxNew "e22035031223fefb37f90b60dbe33323d39ff9cde011757fac597d5edbf60546"
        :set uxPayload 72710776
        :set uxTargetBlocks 75464704
        :set uxTarHash "sha256:3d83cb14b6d4e5b8d06460f7394ff4354e810ca6ca8290ff23341eae2f289a27"
        :set uxTarSize 27514880
        :set uxLaunch 0
    }
}
:if ($uxVariant="arm64-upx" && ($uxFrom="0.93b" || $uxFrom="0.91b" || $uxFrom="0.9b")) do={
    :put "  0.92b"
    :if ($uxWant="0.92b") do={
        :set uxTarget "0.92b"
        :set uxNew "e298f4c239d74b822181ecf7f1fffdf30917412663c7bed7487f7f11934454e4"
        :set uxPayload 28577216
        :set uxTargetBlocks 31330304
        :set uxTarHash "sha256:47c34fd4fc377fe6a2f61128db2397d0846f972b2ee8c58e41843a46fdba34e0"
        :set uxTarSize 20152320
        :set uxLaunch 125829120
    }
}
:if ($uxVariant="armv7" && ($uxFrom="0.93b" || $uxFrom="0.91b" || $uxFrom="0.9b")) do={
    :put "  0.92b"
    :if ($uxWant="0.92b") do={
        :set uxTarget "0.92b"
        :set uxNew "f0e11e68a0c28ec3e2b49b04cdeb24b9c721e6cb430773be099f71626699575b"
        :set uxPayload 67853703
        :set uxTargetBlocks 70713344
        :set uxTarHash "sha256:e8a8952663e399a8a27e7ff2b01a9a5cacd4f25b442d00590e608e51357a1ff7"
        :set uxTarSize 26777600
        :set uxLaunch 0
    }
}
:if ($uxVariant="armv7-upx" && ($uxFrom="0.93b" || $uxFrom="0.91b" || $uxFrom="0.9b")) do={
    :put "  0.92b"
    :if ($uxWant="0.92b") do={
        :set uxTarget "0.92b"
        :set uxNew "87bb7a5a9624f30444f4b2f506f96903994df6dc2cb3080c3fabb00c50badb3b"
        :set uxPayload 23214403
        :set uxTargetBlocks 26075136
        :set uxTarHash "sha256:5d8cbf2409044f6c1057a7416cb685cb8fe5247a74c8a3711b65c841f1d8700c"
        :set uxTarSize 18636800
        :set uxLaunch 104857600
    }
}
:if ($uxVariant="amd64" && ($uxFrom="0.93b" || $uxFrom="0.91b" || $uxFrom="0.9b")) do={
    :put "  0.92b"
    :if ($uxWant="0.92b") do={
        :set uxTarget "0.92b"
        :set uxNew "f086ac29275ae4b315f05e062a48ec40109d1239080fe6f1255534faf9ffc45c"
        :set uxPayload 78982977
        :set uxTargetBlocks 81760256
        :set uxTarHash "sha256:a46335811b7ee399350e4d90de9bef96b4d2c1676cf9a4a44b5b50b0c4fd182c"
        :set uxTarSize 29153280
        :set uxLaunch 0
    }
}
:if ($uxVariant="amd64-upx" && ($uxFrom="0.93b" || $uxFrom="0.91b" || $uxFrom="0.9b")) do={
    :put "  0.92b"
    :if ($uxWant="0.92b") do={
        :set uxTarget "0.92b"
        :set uxNew "74391653f20d44af4067921e5657174a85e84757423317f55f3f12e9778046a3"
        :set uxPayload 31012681
        :set uxTargetBlocks 33783808
        :set uxTarHash "sha256:4b78d99913debb6f986a5058b094a38489df57d3bb7eada8f95f51c6b403eefb"
        :set uxTarSize 22497280
        :set uxLaunch 268435456
    }
}
:if ($uxVariant="386" && ($uxFrom="0.93b" || $uxFrom="0.91b" || $uxFrom="0.9b")) do={
    :put "  0.92b"
    :if ($uxWant="0.92b") do={
        :set uxTarget "0.92b"
        :set uxNew "2edf86fb6764e7014e3fe32c0696c006e1346360c5ad783443819283c117e0aa"
        :set uxPayload 71510440
        :set uxTargetBlocks 74362880
        :set uxTarHash "sha256:0336b170e6d52451dc6e392284ede0d51827cad98c5745e233709d575bd72c9e"
        :set uxTarSize 27607040
        :set uxLaunch 0
    }
}
:if ($uxVariant="386-upx" && ($uxFrom="0.93b" || $uxFrom="0.91b" || $uxFrom="0.9b")) do={
    :put "  0.92b"
    :if ($uxWant="0.92b") do={
        :set uxTarget "0.92b"
        :set uxNew "4257ac9a68bc7af543efe40732eb32c9f2f086ebdd44c2c3f19fdaef58373919"
        :set uxPayload 28388488
        :set uxTargetBlocks 31236096
        :set uxTarHash "sha256:b47625003c113be941448def04b574e82158d8e6bb099173d0e3038525bf25a4"
        :set uxTarSize 21207040
        :set uxLaunch 268435456
    }
}
:if ($uxVariant="arm64" && ($uxFrom="0.93b" || $uxFrom="0.92b" || $uxFrom="0.9b")) do={
    :put "  0.91b"
    :if ($uxWant="0.91b") do={
        :set uxTarget "0.91b"
        :set uxNew "a218b6929e3de2ff0c7127233a189b2c138a00eeeed69d9b978b3309582a9b7c"
        :set uxPayload 79386936
        :set uxTargetBlocks 82141184
        :set uxTarHash "sha256:2f877e2dd871d2c462390536dd54b548e30200782aa8ed97725c90cea9b0468b"
        :set uxTarSize 30515200
        :set uxLaunch 0
    }
}
:if ($uxVariant="arm64-upx" && ($uxFrom="0.93b" || $uxFrom="0.92b" || $uxFrom="0.9b")) do={
    :put "  0.91b"
    :if ($uxWant="0.91b") do={
        :set uxTarget "0.91b"
        :set uxNew "5e5c242850f85705143ea78b6590a0135c571c22ba963ae183fdfdbed968861f"
        :set uxPayload 30595132
        :set uxTargetBlocks 33349632
        :set uxTarHash "sha256:ad0c7e67a180e202fa1b66fb9cfde9eb2110ebecd84553ce95eb4281f64528a9"
        :set uxTarSize 22169600
        :set uxLaunch 125829120
    }
}
:if ($uxVariant="armv7" && ($uxFrom="0.93b" || $uxFrom="0.92b" || $uxFrom="0.9b")) do={
    :put "  0.91b"
    :if ($uxWant="0.91b") do={
        :set uxTarget "0.91b"
        :set uxNew "e34343fbf1ad9010475b9239fe2690729504de56de5f4922c8f35044d2128b28"
        :set uxPayload 74083159
        :set uxTargetBlocks 76943360
        :set uxTarHash "sha256:ee6e27f6d453f6ae440e2d174dc4ea17e15de3fec77cca16c04b1062ed5931b7"
        :set uxTarSize 29911040
        :set uxLaunch 0
    }
}
:if ($uxVariant="armv7-upx" && ($uxFrom="0.93b" || $uxFrom="0.92b" || $uxFrom="0.9b")) do={
    :put "  0.91b"
    :if ($uxWant="0.91b") do={
        :set uxTarget "0.91b"
        :set uxNew "c9c418f47ff93245bb8bfd49b57dfa97e2c8ac46f0b91e154d39ac7180f27518"
        :set uxPayload 25222755
        :set uxTargetBlocks 28082176
        :set uxTarHash "sha256:152392b2681b7a79ff531cc22041d5fdba7df0f702bc7a8746311f1697df2273"
        :set uxTarSize 20643840
        :set uxLaunch 104857600
    }
}
:if ($uxVariant="amd64" && ($uxFrom="0.93b" || $uxFrom="0.92b" || $uxFrom="0.9b")) do={
    :put "  0.91b"
    :if ($uxWant="0.91b") do={
        :set uxTarget "0.91b"
        :set uxNew "2670585588bb27836e7b19b708c447b347ba1183630f1f177b3d3549ceb70c54"
        :set uxPayload 84930689
        :set uxTargetBlocks 87707648
        :set uxTarHash "sha256:c9e0fc28e40f82573bb8e46b5ce1ec3a05d32d9f35a61e24cfc8d1d3af50cc3a"
        :set uxTarSize 32542720
        :set uxLaunch 0
    }
}
:if ($uxVariant="amd64-upx" && ($uxFrom="0.93b" || $uxFrom="0.92b" || $uxFrom="0.9b")) do={
    :put "  0.91b"
    :if ($uxWant="0.91b") do={
        :set uxTarget "0.91b"
        :set uxNew "5d7d39a151ab1927d4d1729a4933dc371286a127458c04b5ecb52109be5c1252"
        :set uxPayload 33483049
        :set uxTargetBlocks 36257792
        :set uxTarHash "sha256:64ad4e17216fe9633042b7bfc31651c80c44ad068fe94d9f4362498faab47e63"
        :set uxTarSize 24975360
        :set uxLaunch 268435456
    }
}
:if ($uxVariant="386" && ($uxFrom="0.93b" || $uxFrom="0.92b" || $uxFrom="0.9b")) do={
    :put "  0.91b"
    :if ($uxWant="0.91b") do={
        :set uxTarget "0.91b"
        :set uxNew "b6ec0f296d9e64f53d3bf8e5c5f7d0884cb6f856acee3fbdb5eb365a9170af69"
        :set uxPayload 77335848
        :set uxTargetBlocks 80187392
        :set uxTarHash "sha256:d6b078e472d6bad44c54dd8eb01dd232ca761dbd2940db4ffb97493d5d26df3a"
        :set uxTarSize 30699520
        :set uxLaunch 0
    }
}
:if ($uxVariant="386-upx" && ($uxFrom="0.93b" || $uxFrom="0.92b" || $uxFrom="0.9b")) do={
    :put "  0.91b"
    :if ($uxWant="0.91b") do={
        :set uxTarget "0.91b"
        :set uxNew "750bbf1ffa894409eecb4467513344f04f101a9b0c3ebecf9822edea3462fcbb"
        :set uxPayload 30569084
        :set uxTargetBlocks 33423360
        :set uxTarHash "sha256:efdee0b169cc076df3374af34cc3d59e5077c25c64a43511446e996e122302b0"
        :set uxTarSize 23388160
        :set uxLaunch 268435456
    }
}
:if ($uxVariant="arm64" && ($uxFrom="0.93b" || $uxFrom="0.92b" || $uxFrom="0.91b")) do={
    :put "  0.9b"
    :if ($uxWant="0.9b") do={
        :set uxTarget "0.9b"
        :set uxNew "0769ddfcb60f33badb76c4050a1de59958156b1470ccce67dd884c63bfe14e14"
        :set uxPayload 78705202
        :set uxTargetBlocks 81461248
        :set uxTarHash "sha256:fa3f4618507d1b7ee2f6901eb971e4cddbcc7e14658bcc816bb0e1bde74d2c98"
        :set uxTarSize 30228480
        :set uxLaunch 0
    }
}
:if ($uxVariant="arm64-upx" && ($uxFrom="0.93b" || $uxFrom="0.92b" || $uxFrom="0.91b")) do={
    :put "  0.9b"
    :if ($uxWant="0.9b") do={
        :set uxTarget "0.9b"
        :set uxNew "de205bb0e939726242fac5d6adf428feb8e77528b0d9204904694fbb20beef35"
        :set uxPayload 30364862
        :set uxTargetBlocks 33120256
        :set uxTarHash "sha256:112b84b587c4587f6c54650bc55571555300111a0d59b33209d61e1fc36238c9"
        :set uxTarSize 21944320
        :set uxLaunch 125829120
    }
}
:if ($uxVariant="armv7" && ($uxFrom="0.93b" || $uxFrom="0.92b" || $uxFrom="0.91b")) do={
    :put "  0.9b"
    :if ($uxWant="0.9b") do={
        :set uxTarget "0.9b"
        :set uxNew "19425c74246e333bd5ca78d54066827195fcbc3f9d8ec4a64f4f68829bbf482c"
        :set uxPayload 73269703
        :set uxTargetBlocks 76128256
        :set uxTarHash "sha256:69d054e22f4c41e7006e1ffe3eafab8b9ad59447d0b2eff278e056f6a4a02c0f"
        :set uxTarSize 29603840
        :set uxLaunch 0
    }
}
:if ($uxVariant="armv7-upx" && ($uxFrom="0.93b" || $uxFrom="0.92b" || $uxFrom="0.91b")) do={
    :put "  0.9b"
    :if ($uxWant="0.9b") do={
        :set uxTarget "0.9b"
        :set uxNew "66637ec2f055bec8320633bfba5fe67a14ee62a2b0452dc105b2b6a53c8caaf4"
        :set uxPayload 24990127
        :set uxTargetBlocks 27848704
        :set uxTarHash "sha256:4be044d4981a46dbf656c8ee1788094d379670ed93aa453e5ff475810358e76c"
        :set uxTarSize 20408320
        :set uxLaunch 104857600
    }
}
:if ([:len $uxTarget]=0) do={:error "List only. Set uvpnMenuTarget to one of the releases above and import again."}
:set uxImage ("golddragon86/universal-vpn-core:" . $uxTarget . "-" . $uxVariant)
:set uxTarName ("universal-vpn-core-" . $uxVariant . ".tar")
:set uxNeed ($uxTarSize + $uxTargetBlocks + 16777216)
:local uxToken ($uxFrom . "-to-" . $uxTarget)
:local uxAllowed ($uxConsent=$uxToken)
:put ("Selected " . $uxToken . " | GitHub Releases | 96 MiB free RAM required")
:if ([:len $uxNew]!=64) do={:error "Unsupported image ID or architecture"}
:if (![/system device-mode get fetch]) do={:error "Terminal bridge needs fetch for a local health check"}
:local uxAddr [:tostr [/interface veth get [find where name="uvpn-main-veth"] address]]
:local uxIp [:toip [:pick $uxAddr 0 [:find $uxAddr "/"]]]
:if ([:typeof $uxIp]!="ip") do={:error "Invalid VETH address"}
:local uxUrl ("http://" . $uxIp . ":9091/api/native/upgrade-check")
:local uxStatus [:deserialize ([/tool fetch url=$uxUrl output=user as-value idle-timeout=5s]->"data") from=json options=json.no-string-conversion]
:if (($uxStatus->"ready")!=true || ($uxStatus->"trial")!=false || [:len ($uxStatus->"version")]=0) do={:error "Original panel is not ready"}
:set uxFrom ($uxStatus->"version")
:local uxRoot ""
:local uxFile "uvpn-upgrade/unused"
:local uxTrial "uvpn-check-ram"
:local uxService "universal-vpn-core"
:local uxIface "uvpn-main-veth"
:local uxGroup "uvpn-main"
:local uxRam
:local uxReceipt
:local uxPrevious ""
:local uxOriginal
:local uxBackup ""
:local uxCurrent
:local uxProbe
:local uxCheckMount
:local uxDown false
:local uxDeleted false
:local uxTmpTouched false
:local uxRegistryTouched false
:local uxBeforeTmp [:tostr [/container config get tmpdir]]
:local uxBeforeReg [:tostr [/container config get registry-url]]
:local uxStep "preflight"
:local uxAttempts 0
:local uxReason "ok"
:local uxFaultFree 0
:local uxRequired $uxNeed
:local uxJournal do={
    :local f [/file find where name=$fileName]
    :if ([:len $f]=0) do={
        /file add name=$fileName type=file contents=$line
    } else={
        :if ([:len $f]!=1 || [/file get $f size]>512 || [:pick [/file get $f contents] 0 6]!="UVPN1|") do={:error "foreign log"}
        /file set $f contents=$line
    }
}
:local uxWrite do={
    :if ([/file get $receipt name]!="uvpn-upgrade/state.txt") do={:error "receipt changed"}
    /file set $receipt contents=$value
    :log info ("UvpnC USB " . [:pick $value 0 8] . " " . [:pick $value ([:find $value "/" 163]+1) [:len $value]] . " free-ram=" . [/system resource get free-memory])
    :if ([/file get $receipt contents]!=$value) do={:error "receipt write"}
}
:local uxOne do={
    :local hits [/container find where name=$service and interface="uvpn-main-veth"]
    :if ([:len $hits]!=1 || [:len [/container find where name=$service]]!=1) do={:error "ambiguous container"}
    :local item [:pick $hits 0]
    :if ([/container get $item root-dir]!=$path || [/container get $item privileged]) do={:error "root or privileges changed"}
    :return $item
}
:local uxExtract do={
    :local end ([/system resource get uptime]+6m)
    :while ([/system resource get uptime]<$end) do={
        :delay 1s
        :if ([/container get $item "download/extract failed"]=true) do={:return false}
        :if ([/container get $item stopped]=true) do={:return true}
    }
    :return false
}
:local uxStop do={
    :if ([/container get $item running]=true) do={/container stop $item}
    :for tick from=1 to=45 do={
        :if ([/container get $item stopped]=true) do={:return true}
        :delay 1s
    }
    :return false
}
:local uxRemove do={
    :if ([/container get $item name]!=$service || [/container get $item root-dir]!=$path || [:tostr [/container get $item interface]]!="uvpn-main-veth") do={:error "unowned container"}
    :if ([/container get $item stopped]!=true && [/container get $item "download/extract failed"]!=true) do={:error "container still busy"}
    /container remove $item
    :for tick from=1 to=60 do={
        :delay 1s
        :if ([:len [/container find where name=$service]]=0 && [:len [/file find where name=[:pick $path 1 [:len $path]]]]=0) do={:return true}
    }
    :error "container removal timeout"
}
:local uxBindings do={
    :if ([:tostr [/container get $item mountlists]]!="uvpn-main" || [:tostr [/container get $item envlists]]!="uvpn-main") do={:error "unexpected bindings"}
    :if ([/container get $item privileged] || [:len [/container get $item env]]>0 || [:len [/container get $item mount]]>0 || [:len [/container get $item devices]]>0) do={:error "unsupported container options"}
    :local data [/container mounts find where list="uvpn-main" and dst="/etc/mihomo" and mode=rw]
    :if ([:len $data]!=1 || [:tostr [/container mounts get $data src]]!=$volume) do={:error "data volume changed"}
}
:local uxFree do={
    :local target $path
    :if ([:pick $target 0 15]="/universal-vpn/" || [:pick $target 0 7]="/flash/") do={:return [/system resource get free-hdd-space]}
    :local diskName [:pick $target 1 [:find $target "/" 1]]
    :local diskId [/disk find where mount-point=$diskName and mounted=yes and mount-filesystem=yes]
    :if ([:len $diskId]!=1 || [/disk get $diskId type]="tmpfs" || [/disk get $diskId mount-read-only]=true) do={:error "persistent disk missing"}
    :return [/disk get $diskId free]
}
:local uxHealth do={
    :local hits 0
    :for tick from=1 to=50 do={
        :delay 2s
        :local good false
        :if ([/container get $item running]=true && [/container get $item image-id]=$digest) do={
            :do {
                :local reply [/tool fetch url=$url output=user as-value idle-timeout=3s]
                :local info [:deserialize ($reply->"data") from=json options=json.no-string-conversion]
                :if (($info->"ready")=true && ($info->"trial")=false && ($info->"version")=$version) do={:set good true}
            } on-error={}
        }
        :if ($good) do={:set hits ($hits + 1)} else={:set hits 0}
        :if ($hits=3 && [/container get $item running]=true && [/container get $item image-id]=$digest) do={:return true}
    }
    :return false
}
:local uxRestoreConfig do={
    :if ($reg && [/container config get registry-url]="https://registry-1.docker.io") do={/container config set registry-url=""}
    :local live [:tostr [/container config get tmpdir]]
    :if ($tmp && ($live="/uvpn-upgrade" || $live="uvpn-upgrade")) do={
        /container config set tmpdir=$prior
        :if ([:tostr [/container config get tmpdir]]!=$prior) do={:error "cannot restore tmpdir"}
    }
}
:local uxCleanup do={
    :local ids [/disk find where slot="uvpn-upgrade" and mount-point="uvpn-upgrade" and type="tmpfs"]
    :if ([:len $ids]!=1 || [:pick $ids 0]!=$diskId) do={:error "RAM disk changed"}
    :if ([:tostr [/container config get tmpdir]]~"^/?uvpn-upgrade") do={:error "temporary directory in use"}
    :foreach c in=[/container find] do={
        :if ([/container get $c "downloading/extracting"]=true || [:tostr [/container get $c root-dir]]~"^/?uvpn-upgrade/") do={:error "RAM disk in use"}
    }
    :foreach f in=[/file find where name~"^uvpn-upgrade/"] do={
        :if ([/file get $f name]!="uvpn-upgrade/state.txt" && [/file get $f name]!="uvpn-upgrade/target.tar") do={:error "unexpected receipt disk contents"}
    }
    :do {/disk remove $diskId} on-error={:delay 1s}
    :delay 1s
    :if ([:len [/disk find where slot="uvpn-upgrade"]]>0) do={:error "temporary disk not released"}
}
:if ([:len [/disk find where slot="uvpn-upgrade" or mount-point="uvpn-upgrade"]]>0 || [:len [/file find where name="uvpn-upgrade"]]>0 || [:len [/container find where name=$uxTrial]]>0) do={:error "RAM update already active or recovery pending"}
:if ([:len [/container find where name="uvpn-usb-next" or name="uvpn-usb-previous"]]>0) do={:error "unfinished USB update"}
:if ($uxBeforeTmp~"^/?uvpn-upgrade") do={:error "temporary directory busy"}
:if (false && [:len $uxBeforeReg]>0 && $uxBeforeReg!="https://registry-1.docker.io" && $uxBeforeReg!="https://registry-1.docker.io/") do={
    :if (!$uxPinned || [:pick $uxBeforeReg 0 8]!="https://") do={:error "different registry"}
}
:if (false && [:len $uxBeforeReg]=0 && ([:len [/container config get username]]>0 || [:len [/container config get password]]>0)) do={:error "registry credentials without URL"}
:if ([:len [/container find where interface=$uxIface]]!=1 || [:len [/container find where name=$uxService]]!=1) do={:error "not a dedicated VETH"}
:foreach c in=[/container find] do={:if ([/container get $c "downloading/extracting"]=true) do={:error "other image download"}}
:set uxOriginal [:pick [/container find where name=$uxService and interface=$uxIface and running=yes] 0]
:if ([:typeof $uxOriginal]!="id" || [/container get $uxOriginal image-id]!=$uxOld || $uxOld=$uxNew) do={:error "source changed"}
:set uxRoot [:tostr [/container get $uxOriginal root-dir]]
:if (!($uxRoot~"^/([a-zA-Z0-9._-]+/)?universal-vpn/rootfs(-[0-9][0-9][0-9]?[0-9]?[0-9]?[0-9]?|-usb-a|-usb-b)?\$") || $uxRoot~"/[.][.]?/") do={:error "unexpected root"}
:local uxData [/container mounts find where list=$uxGroup and dst="/etc/mihomo" and mode=rw]
:if ([:len $uxData]!=1) do={:error "missing data volume"}
:local uxVolume [:tostr [/container mounts get $uxData src]]
:local uxBase [:pick $uxRoot 0 [:find $uxRoot "/rootfs"]]
:local uxLogFile ([:pick $uxBase 1 [:len $uxBase]] . "/image-update.txt")
:local uxProofFile ([:pick $uxBase 1 [:len $uxBase]] . "/image-proof.txt")
:local uxDataLeaf [:pick $uxVolume ([:len $uxBase]+1) [:len $uxVolume]]
:if ($uxVolume!=($uxBase . "/" . $uxDataLeaf) || !($uxDataLeaf~"^data(-[0-9][0-9][0-9]?[0-9]?[0-9]?[0-9]?)?\$")) do={:error "unexpected data location"}
:foreach m in=[/container mounts find] do={
    :local src [:tostr [/container mounts get $m src]]
    :if ($src=$uxRoot || [:pick $src 0 ([:len $uxRoot]+1)]=($uxRoot . "/") || $src~"^/?uvpn-upgrade") do={:error "shared storage"}
}
$uxBindings item=$uxOriginal volume=$uxVolume
:local uxSideBySide false
:local uxStartMin 33554432
# The mount name is user configurable. Resolve its hardware, including a partition's parent.
:local uxUsbDisk do={
    :if ($localRoot=true && $path~"^/(flash/)?universal-vpn/rootfs(-[0-9][0-9][0-9]?[0-9]?[0-9]?[0-9]?|-usb-a|-usb-b)?\$") do={:return "internal"}
    :if (!($path~"^/[a-zA-Z0-9._-]+/universal-vpn/rootfs(-[0-9][0-9][0-9]?[0-9]?[0-9]?[0-9]?|-usb-a|-usb-b)?\$") || $path~"/[.][.]?/") do={:return ""}
    :local loc [:pick $path 1 [:find $path "/" 1]]
    :if ($loc="flash") do={:return ""}
    :local matches [/disk find where mount-point=$loc and mounted=yes and mount-filesystem=yes]
    :if ([:len $matches]!=1) do={:return ""}
    :local vol [:pick $matches 0]
    :if ([/disk get $vol fs]!="ext4" || [/disk get $vol mount-read-only]!=false || [:typeof [/disk get $vol free]]!="num") do={:return ""}
    :local hw $vol
    :if ([/disk get $vol type]="partition") do={
        :local slotName [:tostr [/disk get $vol parent]]
        :local parents [/disk find where slot=$slotName and type="hardware"]
        :if ([:len $parents]!=1) do={:return ""}
        :set hw [:pick $parents 0]
    }
    :if ([/disk get $hw type]!="hardware" || !([:tostr [/disk get $hw interface]]~"^USB")) do={:return ""}
    :return $vol
}

:local uxLocation ""
:if ([:pick $uxRoot 0 15]="/universal-vpn/" || [:pick $uxRoot 0 7]="/flash/") do={:set uxLocation ("internal|" . $uxRoot)}
:local uxInternal ($uxLocation=("internal|" . $uxRoot))
:local uxTmpSize 1048576
:local uxDisk [$uxUsbDisk path=$uxRoot localRoot=$uxInternal]
:if ($uxInternal) do={
    :if ($uxDisk!="internal") do={:error "internal root changed"}
} else={
    :if ([:typeof $uxDisk]!="id") do={:error "an active writable USB ext4 volume is required"}
}
:set uxStartMin 100663296
:set uxTmpSize 67108864
:set uxSideBySide true
:if ([:len $uxLocation]>0 && $uxLocation!=([:tostr $uxDisk] . "|" . $uxRoot)) do={:error "USB installation changed"}
:if ([$uxFree path=$uxRoot]<$uxNeed) do={:error "USB space changed"}
:local uxNext "uvpn-usb-next"
:local uxPrior "uvpn-usb-previous"
:local uxNextRoot ($uxBase . "/rootfs-usb-a")
:if ($uxNextRoot=$uxRoot) do={:set uxNextRoot ($uxBase . "/rootfs-usb-b")}
:local uxScratch ($uxBase . "/usb-pull")
:if ($uxInternal) do={:set uxScratch "/uvpn-upgrade"}
:local uxScratchFile [:pick $uxScratch 1 [:len $uxScratch]]
:local uxLayerDir [:tostr [/container get $uxOriginal layer-dir]]
:if ([:len $uxLayerDir]=0) do={:set uxLayerDir [:tostr [/container config get layer-dir]]}
:local uxDiskPrefix [:pick $uxRoot 0 ([:find $uxRoot "/" 1]+1)]
:if ($uxInternal) do={
    :if ([:len $uxLayerDir]>0 && $uxLayerDir!="/container-layers" && $uxLayerDir!="/flash/container-layers") do={:error "custom layer storage"}
} else={
    :if ([:len $uxLayerDir]>0 && [:pick $uxLayerDir 0 [:len $uxDiskPrefix]]!=$uxDiskPrefix) do={:error "layer cache is on another disk"}
}
:if ([:len [/file find where name=[:pick $uxNextRoot 1 [:len $uxNextRoot]]]]>0 || [:len [/container find where root-dir=$uxNextRoot]]>0) do={:error "USB target exists"}
:foreach m in=[/container mounts find] do={
    :local src [:tostr [/container mounts get $m src]]
    :if ($src=$uxNextRoot || [:pick $src 0 ([:len $uxNextRoot]+1)]=($uxNextRoot . "/") || $src=$uxScratch) do={:error "USB path in use"}
}
:foreach k in={"user";"workdir";"cpu-list";"hostname";"healthcheck-cmd"} do={:if ([:len [:tostr [/container get $uxOriginal $k]]]>0) do={:error "unsupported override"}}
:local uxEntry [:tostr [/container get $uxOriginal entrypoint]]
:local uxCommand [:tostr [/container get $uxOriginal cmd]]
:if (([:len $uxEntry]>0 || [:len $uxCommand]>0) && ($uxEntry!="/bin/sh" || ($uxCommand!="/usr/local/bin/native-entrypoint.sh" && $uxCommand!="/usr/local/bin/pc-ingress.sh"))) do={:error "unexpected boot command"}
:local uxUndoConfig do={
    :if ($tmp && [:tostr [/container config get tmpdir]]=$folder) do={/container config set tmpdir=$prior}
    :if ($reg && [/container config get registry-url]="https://registry-1.docker.io") do={/container config set registry-url=""}
}
:local uxOwn do={
    :if ([/container get $item root-dir]!=$path || [/container get $item image-id]!=$digest || [:tostr [/container get $item interface]]!="uvpn-main-veth" || [/container get $item privileged]) do={:error "container changed"}
}
:local uxSize [/container get $uxOriginal container-size]
:local uxDns [:tostr [/container get $uxOriginal dns]]
:local uxBoot [/container get $uxOriginal start-on-boot]
:local uxLog [/container get $uxOriginal logging]
:local uxHigh [/container get $uxOriginal memory-high]
:local uxHard [/container get $uxOriginal memory-max]
:local uxNote [:tostr [/container get $uxOriginal comment]]
:local uxFreeStart [$uxFree path=$uxRoot]
:if ([:typeof $uxSize]!="num" || $uxSize<1048576 || (!$uxSideBySide && $uxSize>100663296) || $uxPayload<1048576 || $uxPayload>$uxTargetBlocks || $uxTargetBlocks>109051904 || $uxFreeStart<1048576) do={:error "invalid image size or insufficient disk"}
:if ([:len $uxDns]=0) do={:error "missing DNS"}
:if ([/system resource get free-memory]<$uxStartMin) do={:error "insufficient memory"}
:local uxKeep false
:local uxPrefix ($uxJob . "/" . $uxOld . "/" . $uxNew . "/")
:local uxResult "failed"
:local uxStable 0
:local uxLen 0

:put ("UvpnC " . $uxFrom . " -> " . $uxImage . " | Disk space required: " . (($uxNeed + 1048575) / 1048576) . " MiB")
:put "Keep power on and do not reboot for at least 5 minutes AND until completion. Loss of RAM backup can require reinstallation."
:if ($uxLaunch>0) do={:put ("Free RAM required for UPX startup: " . ($uxLaunch / 1048576) . " MiB")}
:if (!$uxAllowed) do={:error "Check only. Back up your data, finish pending jobs and drafts, keep power on. Set uvpnMenuConfirm to the selected token and repeat with the same uvpnMenuTarget."}
:onerror uxWhy in={
    :set uxStep "mount RAM disk"
    /disk add type=tmpfs slot=uvpn-upgrade tmpfs-max-size=$uxTmpSize smb-sharing=no media-sharing=no
    :set uxRam [:pick [/disk find where slot="uvpn-upgrade" and type="tmpfs"] 0]
    :local uxMounted false
    :local uxUntil ([/system resource get uptime]+12s)
    :while (!$uxMounted && [/system resource get uptime]<$uxUntil) do={
        :delay 500ms
        :do {
            :set uxMounted (([/disk get $uxRam mounted]=true) && ([:len [/file find where name="uvpn-upgrade" and type="disk"]]=1))
        } on-error={:set uxMounted false}
    }
    :if (!$uxMounted || [:typeof $uxRam]!="id" || [/disk get $uxRam mount-point]!="uvpn-upgrade") do={:error "RAM disk unavailable"}
    :set uxStep "initialize receipt"
    :delay 1s
    :do { /file add name=uvpn-upgrade/state.txt type=file } on-error={:delay 1s}
    :set uxReceipt [:pick [/file find where name="uvpn-upgrade/state.txt"] 0]
    :if ([:typeof $uxReceipt]!="id") do={:error "RAM receipt missing"}
    $uxWrite receipt=$uxReceipt value=($uxPrefix . "-/starting")
    # Leave an identifiable unfinished job if the process dies before the
    # terminal write. This is diagnostic only and never authorizes recovery.
    :do {
        :local uxStartLine ("UVPN1|" . $uxJob . "|failed|unfinished|starting|0|0|" . $uxNeed . "|" . [:tostr [/system clock get date]] . " " . [:tostr [/system clock get time]])
        $uxJournal fileName=$uxLogFile line=$uxStartLine
    } on-error={:log warning "UvpnC: initial image log unavailable"}
    :log info "UvpnC: image update accepted"
    :delay 4s
    :set uxStep "prepare USB download"
    :if ([$uxUsbDisk path=$uxRoot localRoot=$uxInternal]!=$uxDisk || [$uxFree path=$uxRoot]<$uxNeed) do={:error "USB changed before download"}
    # A release asset needs no registry. Keep the TAR on our own bounded
    # tmpfs and the original container running until RouterOS verifies the ID.
    :set uxStep "download to USB"
    :if ([/disk get $uxRam mount-point]!="uvpn-upgrade" || [/disk get $uxRam mounted]!=true || [/system resource get free-memory]<$uxStartMin) do={:error "RAM staging unavailable"}
    :set uxPrefix ($uxPrefix . $uxOld . "/")
    $uxWrite receipt=$uxReceipt value=($uxPrefix . "pulling")
    :local uxApi "https://api.github.com/repos/golddragon1986-cyber/universal-vpn-core/releases"
    :local uxTar "uvpn-upgrade/target.tar"
    :local uxAsset 0
    :local uxMeta [:deserialize ([/tool fetch url=($uxApi . "/tags/v" . $uxTarget) output=user as-value check-certificate=yes]->"data") from=json options=json.no-string-conversion]
    :if (($uxMeta->"tag_name")!=("v" . $uxTarget) || ($uxMeta->"draft")!=false || ($uxMeta->"prerelease")!=false) do={:error "unexpected release"}
    :foreach uxRow in=($uxMeta->"assets") do={
        :if (($uxRow->"name")=$uxTarName) do={
            :if ($uxAsset!=0 || ($uxRow->"digest")!=$uxTarHash || ($uxRow->"size")!=$uxTarSize || ($uxRow->"state")!="uploaded" || [:typeof ($uxRow->"id")]!="num") do={:error "unexpected archive"}
            :set uxAsset ($uxRow->"id")
        }
    }
    :if ($uxAsset<1 || [:len [/file find where name=$uxTar]]!=0) do={:error "invalid asset or path"}
    :set uxAttempts 1
    /tool fetch url=($uxApi . "/assets/" . $uxAsset) http-header-field="Accept: application/octet-stream" dst-path=$uxTar check-certificate=yes
    :if ([/file get [find where name=$uxTar] size]!=$uxTarSize || [/container get $uxOriginal running]!=true || [$uxUsbDisk path=$uxRoot localRoot=$uxInternal]!=$uxDisk || [$uxFree path=$uxRoot]<$uxNeed) do={:error "archive size or disk changed"}
    :if ([:len [/file find where name=[:pick $uxNextRoot 1 [:len $uxNextRoot]]]]>0 || [:len [/container find where name=$uxNext or root-dir=$uxNextRoot]]>0) do={:error "target in use"}
    /container add name=$uxNext file=$uxTar root-dir=$uxNextRoot layer-dir=$uxLayerDir interface=$uxIface mountlists=$uxGroup envlists=$uxGroup dns=$uxDns logging=$uxLog memory-high=$uxHigh memory-max=$uxHard start-on-boot=no comment=$uxNote
    :set uxCurrent [$uxOne service=$uxNext path=$uxNextRoot]
    :if (![$uxExtract item=$uxCurrent]) do={:error "image extraction failed"}

    :set uxStep "verify new USB image"
    $uxOwn item=$uxCurrent path=$uxNextRoot digest=$uxNew
    $uxOwn item=$uxOriginal path=$uxRoot digest=$uxOld
    $uxBindings item=$uxOriginal volume=$uxVolume
    $uxBindings item=$uxCurrent volume=$uxVolume
    :if ([$uxUsbDisk path=$uxRoot localRoot=$uxInternal]!=$uxDisk || [$uxFree path=$uxRoot]<1048576) do={:error "USB changed before switch"}
    :if ([$uxOne service=$uxService path=$uxRoot]!=$uxOriginal || [$uxOne service=$uxNext path=$uxNextRoot]!=$uxCurrent || [:len [/container find where interface=$uxIface]]!=2 || [/container get $uxOriginal running]!=true || [/container get $uxCurrent stopped]!=true) do={:error "unexpected USB pair"}
    :set uxStep "switch"
    $uxWrite receipt=$uxReceipt value=($uxPrefix . "switching")
    :log info "UvpnC USB: candidate verified, stopping previous container"
    :set uxDown true
    :if (![$uxStop item=$uxOriginal]) do={:error "cannot stop original"}
    :if ($uxLaunch>0) do={
        :for tick from=1 to=15 do={:delay 1s; :if ([/system resource get free-memory]>=$uxLaunch) do={:break}}
        :if ([/system resource get free-memory]<$uxLaunch) do={:set uxRequired $uxLaunch; :error "UPX launch reserve insufficient"}
    }
    /container set $uxOriginal name=$uxPrior
    /container set $uxCurrent name=$uxService
    :if ([$uxOne service=$uxService path=$uxNextRoot]!=$uxCurrent) do={:error "USB switch failed"}
    :set uxStep "trial"
    $uxWrite receipt=$uxReceipt value=($uxPrefix . "trial")
    /container start $uxCurrent
    :if (![$uxHealth item=$uxCurrent url=$uxUrl version=$uxTarget digest=$uxNew]) do={:error "startup not confirmed"}
    $uxOwn item=$uxCurrent path=$uxNextRoot digest=$uxNew
    $uxOwn item=$uxOriginal path=$uxRoot digest=$uxOld
    :if ([$uxUsbDisk path=$uxRoot localRoot=$uxInternal]!=$uxDisk || [/container get $uxCurrent running]!=true || [/container get $uxOriginal stopped]!=true) do={:error "USB pair changed after trial"}
    /container set $uxOriginal start-on-boot=no
    /container set $uxCurrent start-on-boot=$uxBoot
    :set uxResult "ready"
    :log info "UvpnC USB: image confirmed"
    :do {
        $uxRemove item=$uxOriginal service=$uxPrior path=$uxRoot
    } on-error={:log warning "UvpnC USB: check stopped previous container"}
} do={
    :set uxReason "switch"
    :set uxFaultFree [/system resource get free-memory]
    :if ($uxStep="download to USB") do={:set uxReason "download"}
    :if ($uxStep="verify new USB image") do={:set uxReason "integrity"}
    :if ($uxStep="trial") do={:set uxReason "startup"}
    :if ($uxWhy~"USB changed|disk|space|tmpdir") do={:set uxReason "disk"}
    :if ($uxWhy~"UPX launch reserve") do={:set uxReason "ram"}
    :log warning ("UvpnC USB: " . $uxStep . " failed: " . $uxWhy)
    :do { $uxUndoConfig tmp=$uxTmpTouched reg=$uxRegistryTouched folder=$uxScratch prior=$uxBeforeTmp } on-error={:log error "UvpnC USB: check tmpdir and registry"}
    :onerror uxRecovery in={
        $uxOwn item=$uxOriginal path=$uxRoot digest=$uxOld
        :if ([$uxUsbDisk path=$uxRoot localRoot=$uxInternal]!=$uxDisk) do={:error "USB disconnected"}
        :if ([:typeof $uxCurrent]="id") do={
            :if ($uxDown) do={
                $uxOwn item=$uxCurrent path=$uxNextRoot digest=$uxNew
                :if (![$uxStop item=$uxCurrent]) do={:error "cannot stop candidate"}
                /container set $uxCurrent start-on-boot=no
                :if ([/container get $uxCurrent name]=$uxService) do={/container set $uxCurrent name=$uxNext}
            }
        }
        :if ($uxDown) do={
            :if ([/container get $uxOriginal name]=$uxPrior) do={/container set $uxOriginal name=$uxService}
            :if ([$uxOne service=$uxService path=$uxRoot]!=$uxOriginal) do={:error "original changed"}
            /container set $uxOriginal start-on-boot=$uxBoot
            $uxWrite receipt=$uxReceipt value=($uxPrefix . "restoring")
            :if ([/container get $uxOriginal running]!=true) do={/container start $uxOriginal}
            :if (![$uxHealth item=$uxOriginal url=$uxUrl version=$uxFrom digest=$uxOld]) do={:error "original not confirmed"}
            :set uxResult "rollback"
            :log warning "UvpnC USB: previous system confirmed"
        }
        :if ([:typeof $uxCurrent]="id") do={
            :do { $uxRemove item=$uxCurrent service=$uxNext path=$uxNextRoot } on-error={:log warning "UvpnC USB: check inactive download"}
        }
    } do={
        :set uxKeep true
        :log error ("UvpnC USB: recovery required. " . $uxRecovery)
    }
}
# Persist only bounded fields, never RouterOS error text, URLs or credentials.
# Early errors have no backup ID. Always emit the same five-field receipt.
:if ([:len $uxPrefix]=163) do={:set uxPrefix ($uxPrefix . "-/")}
:do {
    :if ($uxKeep && $uxDown) do={:set uxReason "recovery"}
    :local uxLine ("UVPN1|" . $uxJob . "|" . $uxResult . "|" . $uxReason . "|" . $uxStep . "|" . $uxAttempts . "|" . $uxFaultFree . "|" . $uxRequired . "|" . [:tostr [/system clock get date]] . " " . [:tostr [/system clock get time]])
    :if ([$uxFree path=$uxRoot]>=65536) do={
        $uxJournal fileName=$uxLogFile line=$uxLine
        $uxJournal fileName=$uxProofFile line=("UVPN1|" . $uxPrefix . $uxResult)
    }
} on-error={:log warning "UvpnC: cannot save image-update.txt"}
:if ([:typeof $uxReceipt]="id") do={
    :do {
        $uxWrite receipt=$uxReceipt value=($uxPrefix . $uxResult)
        :for tick from=1 to=12 do={
            :delay 1s
            :if ([/file get $uxReceipt contents]=($uxPrefix . $uxResult . "/seen")) do={:break}
        }
    } on-error={:log warning "UvpnC RAM: cannot record final status"}
}

:if ([:typeof $uxRam]="id" && !$uxKeep) do={
    :do { $uxCleanup diskId=$uxRam } on-error={:log warning "UvpnC RAM: check uvpn-upgrade before retrying"}
}
}
