<#
Fails unless a Windows program is built the way the release promises: the GUI subsystem,
ASLR with high entropy, DEP, Control Flow Guard with its function table, a reproducible
link (/Brepro), and the vaultis icon. CI and the release workflow run it on the program
they build.

    pwsh scripts/check-windows-exe.ps1 target/release/vaultis-gui.exe
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Path)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$Bytes = [IO.File]::ReadAllBytes((Resolve-Path -LiteralPath $Path).Path)
function U16([int]$At) { [BitConverter]::ToUInt16($Bytes, $At) }
function U32([int]$At) { [BitConverter]::ToUInt32($Bytes, $At) }
function U64([int]$At) { [BitConverter]::ToUInt64($Bytes, $At) }

if ($Bytes.Length -lt 0x40) { throw "$Path is not a Windows program" }
$Pe = [int](U32 0x3C)
if ($Bytes.Length -lt $Pe + 24 -or (U32 $Pe) -ne 0x4550) { throw "$Path is not a Windows program" }
$Coff = $Pe + 4
$Optional = $Coff + 20
if ((U16 $Optional) -ne 0x20B) { throw "$Path is not a 64-bit Windows program" }
$SectionCount = U16 ($Coff + 2)
$Sections = $Optional + (U16 ($Coff + 16))

# An address in the loaded image, as an offset in the file.
function FileOffset([long]$Rva) {
    for ($i = 0; $i -lt $SectionCount; $i++) {
        $S = $Sections + 40 * $i
        $Start = [long](U32 ($S + 12))
        $Size = [long][Math]::Max((U32 ($S + 8)), (U32 ($S + 16)))
        if ($Rva -ge $Start -and $Rva -lt $Start + $Size) { return [int]($Rva - $Start + (U32 ($S + 20))) }
    }
    throw ('address 0x{0:X} is in no section of {1}' -f $Rva, $Path)
}

$Failures = [Collections.Generic.List[string]]::new()
$Subsystem = U16 ($Optional + 68)
if ($Subsystem -ne 2) { $Failures.Add("subsystem $Subsystem, not 2 (a Windows GUI program)") }
$Characteristics = U16 ($Optional + 70)
foreach ($Flag in @(@(0x0020, 'HIGH_ENTROPY_VA: 64-bit ASLR'), @(0x0040, 'DYNAMIC_BASE: ASLR'),
                    @(0x0100, 'NX_COMPAT: DEP'), @(0x4000, 'GUARD_CF: Control Flow Guard'))) {
    if (-not ($Characteristics -band $Flag[0])) { $Failures.Add("not marked $($Flag[1])") }
}

# The data directories follow the 112-byte fixed part of a 64-bit optional header. Entry
# 10 is the load configuration, where the linker records Control Flow Guard's table.
$Directories = $Optional + 112
$Functions = 0
$LoadConfig = U32 ($Directories + 8 * 10)
if ($LoadConfig -eq 0) { $Failures.Add('no load configuration') }
else {
    $At = FileOffset $LoadConfig
    if ((U32 $At) -lt 0x94) { $Failures.Add('a load configuration too short to hold Control Flow Guard') }
    else {
        $Functions = U64 ($At + 0x88)
        $GuardFlags = U32 ($At + 0x90)
        if (-not ($GuardFlags -band 0x100)) { $Failures.Add('GuardFlags lacks CF_INSTRUMENTED') }
        if (-not ($GuardFlags -band 0x400)) { $Failures.Add('GuardFlags lacks CF_FUNCTION_TABLE_PRESENT') }
        if ($Functions -eq 0) { $Failures.Add("Control Flow Guard's function table is empty") }
    }
}

# Entry 6 is the debug directory. /Brepro adds an entry of type 16, REPRO: the time stamps
# in the file are then a hash of its content, not the time it was linked.
$Debug = U32 ($Directories + 8 * 6)
$Types = @()
if ($Debug) {
    $At = FileOffset $Debug
    $Entries = [Math]::Floor((U32 ($Directories + 8 * 6 + 4)) / 28)
    for ($i = 0; $i -lt $Entries; $i++) { $Types += U32 ($At + 28 * $i + 12) }
}
if ($Types -notcontains 16) { $Failures.Add('not linked with /Brepro: no REPRO debug entry') }

# Entry 2 is the resource directory. Explorer shows the file's first icon group (type 14,
# RT_GROUP_ICON); crates/vaultis-desktop/build.rs puts one there.
$Resources = U32 ($Directories + 8 * 2)
$IconGroups = 0
if ($Resources) {
    $At = FileOffset $Resources
    $Named = U16 ($At + 12)
    for ($i = 0; $i -lt (U16 ($At + 14)); $i++) {
        if ((U32 ($At + 16 + 8 * ($Named + $i))) -eq 14) { $IconGroups++ }
    }
}
if (-not $IconGroups) { $Failures.Add('no icon resource: Explorer would show a generic program icon') }

if ($Failures.Count) {
    foreach ($F in $Failures) { Write-Output "FAIL  ${Path}: $F" }
    exit 1
}
Write-Output "ok    ${Path}: GUI subsystem; ASLR (high entropy), DEP; Control Flow Guard, $Functions functions in its table; linked with /Brepro; has its icon"
