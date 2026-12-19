# Tries a Windows installer on the release runner: installs for the current user, as by default,
# checks the programs (that they are built for this processor and start), their signatures and
# the file type, and uninstalls again.
#
#   pwsh -File packaging/windows/try-setup.ps1 -Setup dist\UmlCraft-1.0.0-windows-arm64-setup.exe `
#     -Machine arm64 [-Signed]
#
# With -Refused it only checks that Setup refuses to install, as the arm64 one does on x64.
param(
    [Parameter(Mandatory)] [string] $Setup,
    [ValidateSet('x64', 'arm64')] [string] $Machine = 'x64',
    [switch] $Signed,
    [switch] $Refused
)
$ErrorActionPreference = 'Stop'

$dir = "$env:LOCALAPPDATA\Programs\UmlCraft"
$arguments = '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/CURRENTUSER'

if ($Refused) {
    $process = Start-Process $Setup -Wait -PassThru -ArgumentList $arguments
    if ($process.ExitCode -eq 0) { throw "$Setup installed on a processor it is not for" }
    if (Test-Path "$dir\umlcraft.exe") { throw "$Setup left umlcraft.exe in $dir" }
    "$Setup refused to install (exit code $($process.ExitCode))"
    exit 0
}

# The machine type in a program's PE header.
function Get-PeMachine([string] $file) {
    $bytes = [System.IO.File]::ReadAllBytes($file)
    $pe = [BitConverter]::ToInt32($bytes, 0x3c)
    switch ([BitConverter]::ToUInt16($bytes, $pe + 4)) {
        0x8664 { 'x64' }
        0xAA64 { 'arm64' }
        default { "unknown ($_)" }
    }
}

$process = Start-Process $Setup -Wait -PassThru -ArgumentList $arguments
if ($process.ExitCode) { throw "$Setup failed with exit code $($process.ExitCode)" }
foreach ($program in 'umlcraft.exe', 'umlcraft-cli.exe') {
    if (-not (Test-Path "$dir\$program")) { throw "$program is not in $dir" }
    $type = Get-PeMachine "$dir\$program"
    if ($type -ne $Machine) { throw "$program is built for $type, not $Machine" }
}
& "$dir\umlcraft-cli.exe" --version
if ($LASTEXITCODE) { throw "umlcraft-cli --version failed with exit code $LASTEXITCODE" }
if ($Signed) {
    foreach ($file in $Setup, "$dir\umlcraft.exe", "$dir\umlcraft-cli.exe", "$dir\unins000.exe") {
        $signature = Get-AuthenticodeSignature $file
        if ($signature.Status -ne 'Valid' -or -not $signature.TimeStamperCertificate) {
            throw "$file is not signed with a timestamp: $($signature.Status)"
        }
    }
}
$open = 'HKCU:\Software\Classes\UmlCraft.Project\shell\open\command'
$command = (Get-Item $open).GetValue('')
if ($command -ne "`"$dir\umlcraft.exe`" `"%1`"") { throw "Unexpected command: $command" }
if ((Get-Item 'HKCU:\Software\Classes\.ucraft').GetValue('') -ne 'UmlCraft.Project') {
    throw '.ucraft is not associated'
}
# The uninstaller runs from a copy and returns at once; wait for it to finish.
Start-Process "$dir\unins000.exe" -Wait -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES',
    '/NORESTART'
for ($i = 0; $i -lt 60 -and (Test-Path $dir); $i++) { Start-Sleep 1 }
if (Test-Path $dir) { throw "Uninstalling left $dir behind" }
if (Test-Path 'HKCU:\Software\Classes\UmlCraft.Project') {
    throw 'Uninstalling left the file type behind'
}
"$Setup installed $Machine programs and uninstalled cleanly"
