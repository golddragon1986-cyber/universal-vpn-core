:local fullBytes 104857600
:local upxBytes 52428800
:if ($pcModel) do={
    # Keep 128/64 MiB free after the one MiB allowance for setup scripts.
    :set fullBytes 135266304
    :set upxBytes 68157440
}
