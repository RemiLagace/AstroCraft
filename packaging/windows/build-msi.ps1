# Fabrique dist\AstroCraft-VERSION-windows-x86_64.msi avec le contenu du .zip que build-qt.ps1 vient de faire.
#
#   powershell -ExecutionPolicy Bypass -File packaging\windows\build-msi.ps1
#
# Les deux fichiers contiennent ainsi exactement le même programme, celui que check.py a vérifié. Il faut le SDK .NET 6 ou
# plus récent (« dotnet »). WiX est téléchargé une fois dans dist\cache\wix : la version 5, libre et sans condition ;
# les suivantes demandent une redevance à certains utilisateurs.
$ErrorActionPreference = 'Stop'
# Lancé depuis PowerShell 7, Windows PowerShell hérite parfois de ses modules, qu'il ne sait pas charger
if ($PSVersionTable.PSEdition -ne 'Core') { $env:PSModulePath = [Environment]::GetEnvironmentVariable('PSModulePath', 'Machine') }
$root = (Resolve-Path "$PSScriptRoot\..\..").Path
$wixVersion = '5.0.2'

function Invoke-Tool([string]$tool, [string[]]$with) {
    & $tool @with
    if ($LASTEXITCODE -ne 0) { throw "$tool $with : code $LASTEXITCODE" }
}

$version = [regex]::Match((Get-Content "$root\app\CMakeLists.txt" -Raw), 'project\(AstroCraft VERSION ([0-9.]+)').Groups[1].Value
$name = "AstroCraft-$version-windows-x86_64"
$zip = "$root\dist\$name.zip"
if (-not (Test-Path $zip)) { throw "dist\$name.zip est introuvable : lancer d'abord build-qt.ps1" }
if (-not (Get-Command dotnet -ErrorAction Ignore)) { throw 'dotnet est introuvable : installer le SDK .NET' }

# « dotnet » : ni message d'accueil, ni certificat de développement, ni statistiques envoyées à Microsoft
$env:DOTNET_NOLOGO = '1'
$env:DOTNET_GENERATE_ASPNET_CERTIFICATE = 'false'
$env:DOTNET_CLI_TELEMETRY_OPTOUT = '1'
$wix = "$root\dist\cache\wix\$wixVersion"
if (-not (Test-Path "$wix\wix.exe")) {
    Invoke-Tool dotnet @('tool', 'install', 'wix', '--version', $wixVersion, '--tool-path', $wix)
}
$work = "$root\dist\cache\msi"
if (Test-Path $work) { Remove-Item $work -Recurse -Force }
New-Item -ItemType Directory -Force $work | Out-Null
# Pas Expand-Archive : lancé depuis PowerShell 7, Windows PowerShell prend parfois le module de l'autre, qui échoue
Add-Type -AssemblyName System.IO.Compression.FileSystem
[IO.Compression.ZipFile]::ExtractToDirectory($zip, "$work\zip")

Invoke-Tool "$wix\wix.exe" @('build', "$PSScriptRoot\astrocraft.wxs", '-arch', 'x64', '-d', "Version=$version",
                             '-d', "Source=$work\zip\AstroCraft", '-d', "Icon=$PSScriptRoot\astrocraft.ico",
                             '-pdbtype', 'none', '-out', "$work\$name.msi")
Move-Item "$work\$name.msi" "$root\dist\$name.msi" -Force
# De quel .zip il vient : release.py le compare à celui que check.py a vérifié
$from = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
$own = (Get-FileHash "$root\dist\$name.msi" -Algorithm SHA256).Hash.ToLower()
[IO.File]::WriteAllText("$root\dist\$name.msi.txt", "Fichier      : $name.msi`nEmpreinte    : $own`nFait avec    : $from`n")
Remove-Item "$work\zip" -Recurse -Force
Write-Host "dist\$name.msi"
