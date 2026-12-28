# Identical selection before download and before extraction, including CHR.
:local model ""
:if ($arch="arm") do={ :set model "armv7" }
:if ($arch="arm64") do={ :set model "arm64" }
:if (($arch="x86") || ($arch="i386") || ($arch="i686")) do={ :set model "386" }
:if (($arch="x86_64") || ($arch="amd64") || ($arch="x86-64")) do={ :set model "amd64" }
:if ([:len $model] = 0) do={ :error "RouterOS ARM, ARM64, x86 or x86_64 required" }
:local pcModel (($model="386") || ($model="amd64"))
:local fullBytes #@ARM_FULL_BYTES@
:local upxBytes 52428800
:if ($pcModel) do={
    # Keep 128/64 MiB free after the one MiB allowance for setup scripts.
    :set fullBytes 135266304
    :set upxBytes 68157440
}
