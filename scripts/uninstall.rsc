{
# UvpnC online removal. Run interactively from a trusted LAN after backing up.
# Only allow-listed releases can supply code. A profile upgrade changes step 04
# without changing the marker. In that case only its verified local copy is valid.
:local pinned "https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/af78b98d821810ffb090fa487cc1bd8b7a1fa41b/version/"
:local locate do={
    :local folders {"universal-vpn"=true;"flash/universal-vpn"=true}
    :foreach diskId in=[/disk find where mount-filesystem=yes] do={
        :local mp [/disk get $diskId mount-point]
        :if ([:len $mp]>0) do={ :set ($folders->($mp . "/universal-vpn")) true }
    }
    :local found ""
    :foreach folder,unused in=$folders do={
        :local mid [/file find where name=($folder . "/universal-vpn.install-marker")]
        :if ([:len $mid]>0) do={
            :if ([:len $found]>0 || [:len $mid]!=1) do={ :error "Multiple installation markers. Check Files." }
            :set found $folder
        }
    }
    :if ([:len $found]=0) do={ :error "No installation marker. Check the drive and Files." }
    :return $found
}
:local base [$locate]
:local marker ($base . "/universal-vpn.install-marker")
:local original [/file get [find where name=$marker] contents]
:local profiles [/container envs find where key="UVPNC_INSTALL_PROFILE"]
:if ([:len $profiles]>1) do={ :error "Multiple installation profiles" }
:local profiled ([:len $profiles]=1)
:local targetName "universal-vpn-core"
:local targetVeth "uvpn-main-veth"
:local profileText ""
:if ($profiled) do={
    :set profileText [:tostr [/container envs get $profiles value]]
    :local names [:toarray $profileText]
    :if ([:len $names]!=7) do={ :error "Invalid UvpnC profile" }
    :set targetName ($names->0)
    :set targetVeth ($names->1)
}
:local release ""
:local upgraded false
:local checkOldGuard false
:local hashes [:toarray ""]
:if ($original="uvpnc-0.91b") do={
    :set release "0.91b"
    :if ($profiled) do={
        :set upgraded true
        :set hashes {"01-install.rsc"="95f58466b640eca09f292d3a45ae2df8a3b1d4ebee58724bcbceb1ef15d989e05845b6d93380491345930d133da4030df6e36e4a9dd1dea32a29119b25b1258d";"05-profile.rsc"="2181bc7d1641d5b121dcb8f91355bb1ddaa2d3f8dc0bb3a5671279da34776f6fee73935f948d0360032e9cb575b10b4fdd880844cef09b84ec57bd31d2a962d9";"02-enable-routing.rsc"="f3a048303a2a9a4ba5ee7f6e90c5526434af381882d80fb21307547bc02399dcaa37f4786787c94c277c08ca0dfddad6558a293a52b7f567540e80b7961ce0d4";"03-disable-routing.rsc"="25f72d4784770c64eae704e9e35d93bac347c7e02c93311a205d1b60b72c16e3d15e07a4711ac12222acea8ea103a143869fac80e6e190f61a2e0078c8da7174";"04-uninstall.rsc"="9d88348fd3d4c6257300055ee96e4226e8d12a170286dd8f5b5130e05f0f799dfce67883f4e0d722a61c292606ac392d1a63caa3ce8f73ed5d6eaf830d092662"}
    } else={
        :set hashes {"01-install.rsc"="95f58466b640eca09f292d3a45ae2df8a3b1d4ebee58724bcbceb1ef15d989e05845b6d93380491345930d133da4030df6e36e4a9dd1dea32a29119b25b1258d";"02-enable-routing.rsc"="110c7a6306bd7042ad3e9b0b876e4ecf583cb16a64e41b118ba71d883c233b2e585f6fc255faf1227f55ed1d43d67bbd6256ee51b206e0d5c152517534089f5b";"03-disable-routing.rsc"="a3f850b368d6195ac13832d45025429397d75ab839bf371aca16bad748c0668cf5cce144f52d78e5b42f39daf599bce4cdd8448b1124b0f66ee4c7828a3e26d1";"04-uninstall.rsc"="7ce260602fbdaabdb81bdf280191305dc23e185a286f94ab55f052aabb6a76cb971d5a685ac62d26dbab9890d8d53d1a87d210086ab3537620ec3f42f00f2152"}
    }
    :set checkOldGuard true
}
:if ($original="uvpnc-0.92b") do={
    :set release "0.92b"
    :if ($profiled) do={
        :set upgraded true
        :set hashes {"01-install.rsc"="a2a1210dad3d50ffbb1774c12af1584d08ef995690404d462324f57e74b5926d4d6bcebe33d628ca6bdddb6e695d31b34b0cf4e409695e5f23305e0bc5650ab6";"05-profile.rsc"="2181bc7d1641d5b121dcb8f91355bb1ddaa2d3f8dc0bb3a5671279da34776f6fee73935f948d0360032e9cb575b10b4fdd880844cef09b84ec57bd31d2a962d9";"02-enable-routing.rsc"="23b9a97a42411320177c75ac9c6140267dea5396cdcdc64d16c9144c48f8954c3cc68e138d290a16f28e119bde63536920b6d2dc2b325762a5aff53877c9a80c";"03-disable-routing.rsc"="8de1aff94df51c5f25f9a6503ad006a4c51e21a138ca88850e40054aa48585e9fe492057c8b6144600f6a17405ed9e5e0fd5a8a65b131467d6ed105bfc434085";"04-uninstall.rsc"="888647181f05747b87e40800c9a968b8a4910c52a4726090a57b345bd7dc88b61caa448762bcdbfa3167f9bd899ec81411c4dd022aaa9c4d9851db5d246a3883"}
    } else={
        :set hashes {"01-install.rsc"="a2a1210dad3d50ffbb1774c12af1584d08ef995690404d462324f57e74b5926d4d6bcebe33d628ca6bdddb6e695d31b34b0cf4e409695e5f23305e0bc5650ab6";"02-enable-routing.rsc"="8948f5864e3e7c28b0b45644df5203e59b2d1d91a831825d659f7cb943bbe6ed18429536b057574b4592af873da3ae84a357d354f995f35c1113592c659d1936";"03-disable-routing.rsc"="e41a471579ce20cb584e61c85ee9c0c7ce61db47dd37c7ef7c09a6b48898e9b816a08a8a4f45f235e73753b3364773f066ac6a54fcffacfef7ec206f5a13173c";"04-uninstall.rsc"="5fb3be1d6448efe981d3b7345b75ab921a1d709a21e4ec72d80f124ada441d67b6459eca1fa81947abffe4dcfdb34d4f58df384954aef7fdb375fa5ea05fae9f"}
    }
    :set checkOldGuard true
}
:if ($original="uvpnc-0.93b") do={
    :set release "0.93b"
    :if ($profiled) do={
        :set upgraded true
        :set hashes {"01-install.rsc"="e0f83a6a8d88c19a2f28c3db7946032d7ab1024634f3e380c1547413227159b7038ca03d5baa670633491088b12ba2f7de2b3e600c602c892abb2d95dda5f02f";"05-profile.rsc"="2181bc7d1641d5b121dcb8f91355bb1ddaa2d3f8dc0bb3a5671279da34776f6fee73935f948d0360032e9cb575b10b4fdd880844cef09b84ec57bd31d2a962d9";"02-enable-routing.rsc"="562dbfb16225600cf4733d55266410eb8574e4fdc9d0252dc4d43002ee5a62312fbe42df96dc157e4349c1a2276d108c987dbc3d1396282e0a340b9480dd9035";"03-disable-routing.rsc"="1eba897ba22ea19d524350e5982453145950422102bc70e79ac14df03ed304083937dfe90c64402a981d866ecf7ff1f714caae9daf1d7dbdab275c8c63520c0f";"04-uninstall.rsc"="2ebd127b2ceb1d6e9289bcbe29c378f933e755b33d11ab900f5fa0f34ed6ef1f36e8f21870e6b268f51a312ae95831e5ad8bcd1da9fc2860cedb7eec97966b0c"}
    } else={
        :set hashes {"01-install.rsc"="e0f83a6a8d88c19a2f28c3db7946032d7ab1024634f3e380c1547413227159b7038ca03d5baa670633491088b12ba2f7de2b3e600c602c892abb2d95dda5f02f";"02-enable-routing.rsc"="30b95becb83d4ed992b57ee8537f6d2fb0db03e170c17095ed38a5a5753ca066e7431a0d4eae5258a272fa2887e438bf987a544f068e848f35cfdf4f5569deef";"03-disable-routing.rsc"="bed7e34319af5b750e880e2d07c24adbafac97bc354340e2cb92008ae5ed273f8b1079769aac617312ef9c94e59bdf7a417ef93a52cb0b9f7013a96941125bbd";"04-uninstall.rsc"="93fe02b951a904b0d44760398a77a8f582b650b972612fa2a603e624960241335c860a7ff56c89738e53b5545c3ce1ece7e66f736d0568f8537f3be09e1f8226"}
    }
    :set checkOldGuard true
}
:if ($original="uvpnc-0.94b") do={
    :set release "0.94b"
    :if ($profiled) do={
        :set upgraded true
        :set hashes {"01-install.rsc"="3f2bb9b9046b3a3b6fee453730a2ba1cd5e7754b18ba60875dc6334dad58a9bad35e1cc16a08549ffd3ba89594061e30681a31f1a0ac3c6925a6bbe81d1c5e64";"05-profile.rsc"="2181bc7d1641d5b121dcb8f91355bb1ddaa2d3f8dc0bb3a5671279da34776f6fee73935f948d0360032e9cb575b10b4fdd880844cef09b84ec57bd31d2a962d9";"02-enable-routing.rsc"="1ee761714b156890878595763ba6da96ff6fba3319c861b2782fc3de8e3a4c0a5be62880a79ef465646e230e41a070a2a6bcd766b63884dd730f1269d264101d";"03-disable-routing.rsc"="4c4e402d7259d3782037e179deaceecd73baae2f5e4de3c0c1e6ca884055ee39a8c673359459ba08a21ba800c44e6299ad0313859b1dfc1ac7f784092c5f5e90";"04-uninstall.rsc"="3e87dd5d12315941b572f8c2e8c57c14029fa19e12c7c097b2cff19c26463fcd64e6247e64c3c1458933d0cee5dd14b08a4be4229715d173ad5ff182a753aff2"}
    } else={
        :set hashes {"01-install.rsc"="3f2bb9b9046b3a3b6fee453730a2ba1cd5e7754b18ba60875dc6334dad58a9bad35e1cc16a08549ffd3ba89594061e30681a31f1a0ac3c6925a6bbe81d1c5e64";"02-enable-routing.rsc"="8d4c803428bf8e1965d11469f6a6d059dc0c031e3702863623e410fbed10a0da57607b6e6d532c4a912404f6ebd6c6ebc38fe278f3552e976513e72b50306abb";"03-disable-routing.rsc"="1d5c6ca08bee71379b749affea401a426db2c2f9ed121c844093a69448405b248e634e6a8744d17ddfc21c0f7860c372736d8ea99e4158b63c27321f5bedf478";"04-uninstall.rsc"="a7ba6d970dcb225a8fc12b38107a268a6bd0d365f6f51ed2b0ef6a11b3799501867435aae63744006fa81afd9bac8d18c0b67e08002cb23e5baebe28a7363ea6"}
    }
    :set checkOldGuard true
}
:if ($original="uvpnc-0.95rc") do={
    :set release "0.95rc"
    :if ($profiled) do={
        :set upgraded true
        :set hashes {"01-install.rsc"="1c0a9e05dd1b7068bebe022711265f03462dbad58fd77fa1e488f572ea16dc27cc89af258963235cac945eaa3ab7ef6a91729e2c85260d19ef1a199f1689cde6";"05-profile.rsc"="2181bc7d1641d5b121dcb8f91355bb1ddaa2d3f8dc0bb3a5671279da34776f6fee73935f948d0360032e9cb575b10b4fdd880844cef09b84ec57bd31d2a962d9";"02-enable-routing.rsc"="cab31bd7b746829224c998be74e96b57d6949eab9ce0f5b0cba86ed0fce7e7fa31db8b87276ba6ef5e8b65f4d1e0c7753fd23846c43e79e7802e590996fa324a";"03-disable-routing.rsc"="183f12b2e521da8e23977b7c78c12cc56426fb7664303e6591eaf0cd654b51c1f21414576d5dd3309a3adce28cbe28f11f40461f07e650c5fbf06fe8615f0678";"04-uninstall.rsc"="a50e0c32f4d81538debe0e923adc48b1493a071b94ae69d209014e85b4f63974c1564704f29f6569d70bb8e0bb8d8fd03609b773b0cd5141cd644475d372cd69"}
    } else={
        :set hashes {"01-install.rsc"="1c0a9e05dd1b7068bebe022711265f03462dbad58fd77fa1e488f572ea16dc27cc89af258963235cac945eaa3ab7ef6a91729e2c85260d19ef1a199f1689cde6";"02-enable-routing.rsc"="5367966e1085d06465510f7bebd34ab92f1a11ec7221b34a2c5c2ffa94f9867975a5a137bed394dd55e30c16f72566467e2bdd118d371ccaddb483831fcc8d65";"03-disable-routing.rsc"="9ed7b2a424c03aab619574e9251364f97d670dc1207ad55f2f8004641cb1b329972ff9b838daddf6d3b0a5d12bdda32e3b6f9867bfda8b6e23c3dfd291541566";"04-uninstall.rsc"="63f5f8469fb51297ef31657d61736ed9b5b847f4c89cde11cd28b7aed9c186861d34d4ce58eb55a3219a7e97c094a4327e8ceb321faab6584c3e112e326f1dc0"}
    }
    :set checkOldGuard true
}
:if ($original="uvpnc-0.95b") do={
    :set release "0.95b"
    :if ($profiled) do={
        :set upgraded true
        :set hashes {"01-install.rsc"="75f3c5a537db06ae2d154bf4d65447d7c4141cfc0e6cdf8b40af5e6e02650f8ae485a7690e395978353ef03d75f620e13fd13b69b207ea5cca8298bdb5217eaa";"05-profile.rsc"="2181bc7d1641d5b121dcb8f91355bb1ddaa2d3f8dc0bb3a5671279da34776f6fee73935f948d0360032e9cb575b10b4fdd880844cef09b84ec57bd31d2a962d9";"02-enable-routing.rsc"="fddb1d48c73ead0662a9f9ecd5ec6e4d747c105f06f8c9d9f22feb5dc38791fe0fde342eb3419e470fb331a0be944ba66cbfff07ef8cb5a5cf313ea01a6e2b0b";"03-disable-routing.rsc"="f4d2f68ee9a5f265ce14ae2420227a8e23f9fc5c495d7b7a67905a55ccb633ed9d3665a8f05ed3d2933cda41c03d73bbb954a2f728d0bea144ba24c954e57bbc";"04-uninstall.rsc"="701bb4590e4765ff88de8de6e1d01b14ecd671dbc819680d8cdd07d5c1ead32b531237958569cec908f703128051ffa17e7495e816a138746277cc48ebb0dd7f"}
    } else={
        :set hashes {"01-install.rsc"="75f3c5a537db06ae2d154bf4d65447d7c4141cfc0e6cdf8b40af5e6e02650f8ae485a7690e395978353ef03d75f620e13fd13b69b207ea5cca8298bdb5217eaa";"02-enable-routing.rsc"="7dbe955a395a806286683b8e378db962e35c3b058ea4d50fdbb0f8d23ea16bc0eace7098e7f8c327c7671a546235f67040ee206e1824a5d3e9b1b10eee081024";"03-disable-routing.rsc"="b856c0a0a4adab3a1f05cb98c7920b0713adabfbcb364fb1fc5be738123fd2cc1236a91afe38365040ce9de81b6d3344f9e7538359cff210e08d2d00370862d3";"04-uninstall.rsc"="548bb422b096340b4cac007f8b4912b0b8e81a344cc4a57599947b33909186e1868b8f934e24fb85afa1f333c676813692d59eac5aa6b701c7b75c1330052bd3"}
    }
    :set checkOldGuard true
}
:if ($original="uvpnc-0.96b") do={
    :set release "0.96b"
    :if ($profiled) do={
        :set upgraded true
        :set hashes {"01-install.rsc"="68b2a3b8574c7b162bc41f1fdbb1e8dcacab7e5b6465c8847d53a0c7c159474d740718d3c9e562e8e4de067bfc7517782507802d09677bd8a44e99e0529f63d1";"05-profile.rsc"="2181bc7d1641d5b121dcb8f91355bb1ddaa2d3f8dc0bb3a5671279da34776f6fee73935f948d0360032e9cb575b10b4fdd880844cef09b84ec57bd31d2a962d9";"02-enable-routing.rsc"="d629b94f0d2699404f551bbfe9c5bb837ddd80f3431cc7c8ccee1c22c158566b559cd600c6c83385a0fbd4dfca932c83fed9d970ac481bc08d47d7d4a133a458";"03-disable-routing.rsc"="6cec5e706baeb642307bc0f9a60b2a1cc7d16ab05d03d0cd73a3e571fb471440a2dfeb2d2a85d2e58f1ef0f9760144317b060cb9774ce3ba6aed214ff11aae7c";"04-uninstall.rsc"="a1d642c20ff0b6b12f19951e1b573ef8d70631e51ff65caaa8774aacbad1ec21c64fa4104526f1c149109ec7c1f42000ecee8ec44580879bdfb3732710a8fde6"}
    } else={
        :set hashes {"01-install.rsc"="68b2a3b8574c7b162bc41f1fdbb1e8dcacab7e5b6465c8847d53a0c7c159474d740718d3c9e562e8e4de067bfc7517782507802d09677bd8a44e99e0529f63d1";"02-enable-routing.rsc"="a86a308eebabb3f0bd471292f52320fa7197f8b8c005257188ad7546e4ffe5d1c6bad6b755ac22a9a8a3690274a5ca6094406385b8b2d4a79fec22b18095ea5b";"03-disable-routing.rsc"="b082ca0fae0717a2135dda533d95ebf94e415aa4bb0b7395fe5cdadaf75a828001f354050106ab3a104a330b1c9e3466794427e77836020baf489d095161ee38";"04-uninstall.rsc"="f8cc741f5ee105e3dc8fc368b4970d9e72ef1c47b11114dd27e0db5269faf10841110bb576e5bfdaef84e89db090c16313853e2470c01ffcd9c0ab4b3cdd2088"}
    }
}
:if ($original="uvpnc-0.97b") do={
    :set release "0.97b"
    :if ($profiled) do={
        :set upgraded true
        :set hashes {"01-install.rsc"="557d580bd967d2dcae476368e1c1f9c52b959ab124e1e7798de238c0810cc934fb6b3103ef64f54bc4d55e91aeb74878782d747f37df2aa6a48d7c703cd78cdc";"05-profile.rsc"="2181bc7d1641d5b121dcb8f91355bb1ddaa2d3f8dc0bb3a5671279da34776f6fee73935f948d0360032e9cb575b10b4fdd880844cef09b84ec57bd31d2a962d9";"02-enable-routing.rsc"="6f77d3d9ffef1d632adbb44687b8012b4ed98954793053699d310d297ff7a2cb54ba516020b6d35f13d4128a7a06b3f2978a8fba2a2e35a3ab08b24d593d6a6c";"03-disable-routing.rsc"="af06e91aa9ae84741df56feddc21f37ccccccf147b6b20dc7b168104327fd54400eca70760280b42ff0ce8ed58d386b22d6abb3851c4234f9de75356bdd9f2ea";"04-uninstall.rsc"="a46122e4c5a653831e5488cf4346949443865abfe41e14480550abb4cab7024112f1740697c61cd01b3ad327f9687b1d7f0d224bc62f9ad26ca2ab8b17b340ae"}
    } else={
        :set hashes {"01-install.rsc"="557d580bd967d2dcae476368e1c1f9c52b959ab124e1e7798de238c0810cc934fb6b3103ef64f54bc4d55e91aeb74878782d747f37df2aa6a48d7c703cd78cdc";"02-enable-routing.rsc"="5236369d457f7aa6e3f7fdfb7ca4fb09d60b60b451db4e772f95b747be1adc7d3dbee620d9307a3b0893b113220545040e85a38dfafd503448aaee4059399953";"03-disable-routing.rsc"="94b747c94584b8782e1a92880fd882ace3dfb3dff9637e6ade35932a3b34024db5548669af5d30858c2ecd836909a9c59593491bfd22e764c830a98db29e2199";"04-uninstall.rsc"="0c86d0e03fc4738d23f5bfc3aae12517f95da44e9333686b038702d91330ed9f00735171e2570293727c6521b4143adcd72bad64ec55ceae2d3e58e50eb6f45e"}
    }
}
:if ($original="uvpnc-0.971b") do={
    :set release "0.971b"
    :if (!$profiled) do={ :error "Missing installation profile" }
    :set hashes {"01-install.rsc"="0103fed8901316cbdc5c2470a416904a086ac9234b8731f74b64141966467012c3274a706888c8cc03d13f041b5049bdd954e870e58f4c041f59a7b1191dc710";"02-enable-routing.rsc"="d02337447d14f09e970c5f4306f7c4fe1dd006fd88a42d2155cbcec141d6b4060112e8bed21ea5a62189cce343bd66f48d2dbfd2b0ef866f4535270b8323d9c2";"03-disable-routing.rsc"="c19a3c9a7f932b5589338482833932b8fc785f86bd8555172af7475da5d37c90b0101d96f156c923798bb608ea038b41de5566d022ffc65e9fd0e176e26c9e97";"04-uninstall.rsc"="601da0818a0760eaf8469f4a94669d03f580700d276272844e6f20954c1872925e9c312b327d6ff894a4f0a3ae4d23719408124b578ed715010ae65e6c4d5e37";"05-profile.rsc"="2181bc7d1641d5b121dcb8f91355bb1ddaa2d3f8dc0bb3a5671279da34776f6fee73935f948d0360032e9cb575b10b4fdd880844cef09b84ec57bd31d2a962d9"}
}
:if ($original="uvpnc-0.98b") do={
    :set release "0.98b"
    :if (!$profiled) do={ :error "Missing installation profile" }
    :set hashes {"01-install.rsc"="a5e99cd3693fdf227e93c4ce3d93b15c8b8f8881e0ef0987c54cb082cabe753417af1b2b068a88dfcd8b29e22dfd75dd7b495dce697c29292278bea0e0a16b27";"02-enable-routing.rsc"="5def465e70635a3a8e62cfbcfc3301ace53a2659ae946114cc6bc148b76e0c40b5e830560388fe2c73ae1b3ff11e920c1b870505d6563626ac49a89d1e6ec4be";"03-disable-routing.rsc"="0d04be72c4f042312d9aa67d1e07f9bfd944cbe875807935a9de489cd7d369387192eacad820e18264e6d16a44679f25c5561ba1d063f552577fc529de095288";"04-uninstall.rsc"="f19f3f6883840478db96bb01dba318a9ad6d4f3bd0ec6a75b3f6ac2d711bc58fe5dadd410ce0ed8f7ce47db7982b0ad73f3f23d697c23ab123b49462a14e02e4";"05-profile.rsc"="42806baba2ba9c2b1175a7e26a0aa3db3347b199158171e6200ea8bc5a1d6a1b61a0c91feeaed59f0a247d0b92f2398284e989b112698bdf3ce14f47330d6b01"}
}
:if ([:len $release]=0) do={ :error "Unsupported installation marker. Use the original uninstaller." }
:local verifyTarget do={
    :if ($4 && ([:len [/tool netwatch find where name="uvpn-guard" or comment~"^uvpn-guard/"]]>0 || [:len [/ip firewall address-list find where list~"^uvpn-guard-"]]>0 || [:len [/ip firewall filter find where comment~"^uvpn-guard/"]]>0 || [:len [/ip firewall nat find where comment~"^uvpn-guard/"]]>0 || [:len [/ip firewall raw find where comment~"^uvpn-guard/"]]>0 || [:len [/ip firewall mangle find where comment~"^uvpn-guard/"]]>0)) do={ :error "Remove emergency monitoring before using this older step 04." }
    :if ([:len [/ip firewall nat find where comment~"^uvpn-access/v1 "]]>0 || [:len [/ip firewall filter find where comment~"^uvpn-access/v1 "]]>0) do={ :error "Disable panel access restrictions in Security first." }
    :if ([:len [/container find where name="uvpn-083-backup"]]>0) do={ :error "Migration backup found. Check both installations." }
    :local ids [/container find where name=$1 and interface=$2]
    :if ([:len $ids]!=1) do={ :error "Cannot identify one UvpnC container" }
    :local selected [:tostr [/container get $ids root-dir]]
    :if ([:pick $selected 0 1]="/") do={ :set selected [:pick $selected 1 [:len $selected]] }
    :if ($selected!=($3 . "/rootfs") && $selected!=($3 . "/rootfs-usb-a") && $selected!=($3 . "/rootfs-usb-b")) do={ :error "Unexpected UvpnC root directory" }
    :if ([:len [/container find where downloading=yes or extracting=yes]]>0) do={ :error "Wait for container downloads and extraction." }
    :return ($ids->0)
}
:local targetId [$verifyTarget $targetName $targetVeth $base $checkOldGuard]
:local localStep [/file find where name=($base . "/04-uninstall.rsc")]
:local expected ($hashes->"04-uninstall.rsc")
:local body ""
:if ([:len $localStep]>0) do={
    :if ([:len $localStep]!=1) do={ :error "Ambiguous uninstall script" }
    :set body [/file get $localStep contents]
    :if ([:convert $body from=raw to=hex transform=sha512]!=$expected) do={ :error "Local step 04 differs. Check the installation and profile update." }
}
:if ($upgraded) do={
    :if ([:len $localStep]!=1) do={ :error "Missing updated local step 04. Check the profile backup." }
    :put "Profile upgrade: using the verified local step 04."
} else={
    :local reply [/tool fetch url=($pinned . $release . "/universal-vpn/04-uninstall.rsc") check-certificate=yes output=user as-value]
    :set body ($reply->"data")
}
:if ([:convert $body from=raw to=hex transform=sha512]!=$expected) do={ :error "Step 04 SHA-512 mismatch" }
:local runRemoval [:parse $body]
:put ("Container: " . $targetName . " | VETH: " . $targetVeth . " | " . $original)
:put ("Folder: " . $base . " | This permanently removes UvpnC, its settings, subscriptions and data.")
:local answer [:terminal/ask "Type DELETE to remove UvpnC or press Enter to cancel: "]
:if ([:typeof $answer]!="str" || $answer!="DELETE") do={ :error "Cancelled. Nothing removed." }
:local currentProfiles [/container envs find where key="UVPNC_INSTALL_PROFILE"]
:if ([:len $currentProfiles]!=[:len $profiles]) do={ :error "Installation profile changed. Cancelled." }
:if ($profiled) do={
    :if ([:tostr [/container envs get $currentProfiles value]]!=$profileText) do={ :error "Installation profile changed. Cancelled." }
}
:if ([$locate]!=$base || [/file get [find where name=$marker] contents]!=$original || [$verifyTarget $targetName $targetVeth $base $checkOldGuard]!=$targetId) do={ :error "Installation changed. Cancelled." }
# Step 04 consumes its confirmation before checking ownership and making changes.
:if ($release="0.91b") do={ :global uvpnRemove091 "DELETE-0.91b" }
:if ($release="0.92b") do={ :global uvpnRemove092 "DELETE-0.92b" }
:if ($release="0.93b") do={ :global uvpnRemove093 "DELETE-0.93b" }
:if ($release="0.94b") do={ :global uvpnRemove094 "DELETE-0.94b" }
:if ($release="0.95rc") do={ :global uvpnRemove095rc "DELETE-0.95rc" }
:if ($release="0.95b") do={ :global uvpnRemove095 "DELETE-0.95b" }
:if ($release="0.96b") do={ :global uvpnRemove096 "DELETE-0.96b" }
:if ($release="0.97b") do={ :global uvpnRemove097 "DELETE-0.97b" }
:if ($release="0.971b") do={ :global uvpnRemove0971 "DELETE-0.971b" }
:if ($release="0.98b") do={ :global uvpnRemove098 "DELETE-0.98b" }
$runRemoval
:if ([:len [/file find where name=$marker]]>0 || [:len [/container find where name=$targetName]]>0) do={ :error "Removal incomplete. Check the RouterOS log." }
# Remove only byte-identical setup files. No wildcard or recursive directory removal.
:foreach step,digest in=$hashes do={
    :local filePath ($base . "/" . $step)
    :local entry [/file find where name=$filePath]
    :if ([:len $entry]=1 && [/file get $entry type]!="directory") do={
        :local actual [:convert [/file get $entry contents] from=raw to=hex transform=sha512]
        # The manual profile ZIP uses the 0.97b header on its companion 05.
        :if ($actual=$digest || ($upgraded && $release="0.97b" && $step="05-profile.rsc" && $actual="14ed6600a97a804a39e4b72697c70768af110f2080561d1b08a92759c0ee6b8c08ccafd27ae2cbaba9f0819ffb9bb8125277a7ff11bf5fe65b937472dbd12bcb")) do={
            /file remove $entry
        } else={ :put ("Kept modified file: " . $filePath) }
    }
}
:put ("UvpnC removed. Check client DNS and Internet access. Inspect remaining files in " . $base)
}
