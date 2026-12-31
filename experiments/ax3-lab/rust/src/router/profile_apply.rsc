# Called with a pinned script digest. A plain import never applies a change.
:if ($permit!="@JOB@") do={ :error "Confirm this exact change in UvpnC" }
@PROBE@
:local expected "@PROOF@"
:if ([$upInspect]!=$expected) do={ :error "UvpnC installation changed. Check again." }
:local folder "@FOLDER@"
:local dir "@DIR@"
:local steps {"02-enable-routing.rsc";"03-disable-routing.rsc";"04-uninstall.rsc"}
:local originals @OLD@
:local replacements @NEW@
:local defaults "@DEFAULTS@"
:local task [/system script find where name="uvpn-main-veth-change" and comment="uvpn-main: veth worker"]
:local target [/container find where name="universal-vpn-core" and interface="uvpn-main-veth" and running=yes]
:local oldWorker [/system script get $task source]
:local upRead do={
    :local id [/file find where name=$1]
    :if ([:len $id]!=1) do={ :error "Missing UvpnC file" }
    :local text [/file get $id contents]
    :if ([:convert $text from=raw to=hex transform=sha512]!=$2) do={ :error "UvpnC file changed" }
    :return $text
}
:local upSave do={
    :local id [/file find where name=$1]
    :if ([:len $id]=0) do={
        /file add name=$1 type=file contents=$2
        :set id [/file find where name=$1]
    }
    :if ([:len $id]!=1 || [/file get $id contents]!=$2) do={ :error "Cannot verify backup" }
}
:local upHealth do={
    :local reply [/tool fetch url="http://@IP@:9091/api/native/veth-health" src-address=@GATEWAY@ output=user as-value idle-timeout=3s]
    :local info [:deserialize ($reply->"data") from=json options=json.no-string-conversion]
    :return (($info->"ok")=true && ($info->"cidr")="@CIDR@" && ($info->"gateway")="@GATEWAY@" && ($info->"profile_hash")="@PFHASH@" && ($info->"profile_managed")=$1)
}
:local note [/file find where name=($dir . "status.txt")]
:if ([:len $note]!=1 || [/file get $note contents]!="ready") do={ :error "Request already used" }
# Bare positional true/false arguments are strings on RouterOS.
:local absent false
:local present true
:if (![$upHealth $absent]) do={ :error "Check the panel and REST first" }
:local staged [$upRead ($dir . "05-profile.rsc") "@STEPHASH@"]
:local worker [:pick $staged @BEGIN@ @END@]
:if ([:convert $worker from=raw to=hex transform=sha512]!="@WORKERHASH@") do={ :error "Worker integrity error" }
:foreach upName in=$steps do={
    :local checked [$upRead ($dir . $upName) ($replacements->$upName)]
    :local before [$upRead ($folder . $upName) ($originals->$upName)]
    $upSave ($dir . $upName . ".bak") $before
}
$upSave ($dir . "worker.bak") $oldWorker
:if ([$upInspect]!=$expected || [/file get $note contents]!="ready") do={ :error "Configuration changed during preparation" }
:local added false
:local flipped false
:local restarted false
:local touched [:toarray ""]
:local stepId
:local envId
:local failure "install"
/file set $note contents="running"
:onerror reason in={
    /system script set $task source=$worker
    :set flipped true
    :if ([/system script get $task source]!=$worker) do={ :error "Worker source changed" }
    :foreach upName in=$steps do={
        :local before [$upRead ($folder . $upName) ($originals->$upName)]
        :local after [$upRead ($dir . $upName) ($replacements->$upName)]
        :local id [/file find where name=($folder . $upName)]
        :if ([:len $id]!=1) do={ :error "Missing destination" }
        /file set $id contents=$after
        :set touched ($touched,$upName)
        :local verified [$upRead ($folder . $upName) ($replacements->$upName)]
    }
    :if ([:len [/file find where name=($folder . "05-profile.rsc")]]!=0) do={ :error "Unexpected profile file" }
    /file add name=($folder . "05-profile.rsc") type=file contents=$staged
    :set stepId [/file find where name=($folder . "05-profile.rsc")]
    :local verified [$upRead ($folder . "05-profile.rsc") "@STEPHASH@"]
    :if ([:len [/container envs find where key="UVPNC_INSTALL_PROFILE"]]!=0) do={ :error "Unexpected profile" }
    /container envs add list=uvpn-main key=UVPNC_INSTALL_PROFILE value=$defaults
    :set added true
    :set envId [/container envs find where list="uvpn-main" and key="UVPNC_INSTALL_PROFILE" and value=$defaults]
    :if ([:len $envId]!=1) do={ :error "Profile write error" }
    :set failure "restart"
    /container restart $target
    :set restarted true
    :local ok 0
    :for tick from=1 to=42 do={
        :if ($ok<2) do={
            :delay 2s
            :do {
                :if ([$upHealth $present]) do={ :set ok ($ok+1) } else={ :set ok 0 }
            } on-error={ :set ok 0 }
        }
    }
    :if ($ok<2) do={ :error "Health timeout" }
    :foreach name in=$steps do={
        :local checked [$upRead ($folder . $name) ($replacements->$name)]
    }
    :if ([/system script get $task source]!=$worker) do={ :error "Worker changed" }
    /file set $note contents="ok"
    :log info "UvpnC profile worker installed. Panel and REST confirmed."
} do={
    :local failed false
    :do {
        :if ($added) do={
            :if ([:len $envId]!=1 || [/container envs get $envId value]!=$defaults || [/container envs get $envId key]!="UVPNC_INSTALL_PROFILE" || [/container envs get $envId list]!="uvpn-main") do={ :error "Changed profile" }
            /container envs remove $envId
        }
    } on-error={ :set failed true }
    :do {
        :if ($flipped) do={
            :if ([/system script get $task source]!=$worker) do={ :error "Changed worker" }
            /system script set $task source=$oldWorker
            :if ([/system script get $task source]!=$oldWorker) do={ :error "Restore failed" }
        }
    } on-error={ :set failed true }
    :foreach upName in=$touched do={
        :do {
            :local ours [$upRead ($folder . $upName) ($replacements->$upName)]
            :local original [$upRead ($dir . $upName . ".bak") ($originals->$upName)]
            /file set [find where name=($folder . $upName)] contents=$original
            :local restored [$upRead ($folder . $upName) ($originals->$upName)]
        } on-error={ :set failed true }
    }
    :do {
        :if ([:len $stepId]=1) do={
            :if ([/file get $stepId contents]!=$staged || [/file get $stepId name]!=($folder . "05-profile.rsc")) do={ :error "Changed profile file" }
            /file remove $stepId
        }
    } on-error={ :set failed true }
    :if ($restarted && !$failed) do={
        :do {
            :if ([/container get $target running]=true) do={ /container restart $target } else={ /container start $target }
            :local ok false
            :for tick from=1 to=42 do={
                :if (!$ok) do={
                    :delay 2s
                    :do { :set ok [$upHealth $absent] } on-error={}
                }
            }
            :if (!$ok) do={ :set failed true }
        } on-error={ :set failed true }
    }
    :if ($failed) do={ /file set $note contents="manual" } else={ /file set $note contents=("restored-" . $failure) }
    :log error ("UvpnC profile update failed at " . $failure . ". Check " . $dir . "status.txt")
    :error "Profile update failed. Check UvpnC."
}
@REGISTRY_DEFAULT@
