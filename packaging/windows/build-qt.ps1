# Fabrique dist\AstroCraft-qt-VERSION-windows-x86_64.zip : l'application native, sans Python ni navigateur.
#
#   powershell -ExecutionPolicy Bypass -File packaging\windows\build-qt.ps1
#
# Il faut Qt dans $env:ASTROCRAFT_DEV, ~\.local\share\astrocraft-dev sinon, Rust et le compilateur C++ de
# Visual Studio Build Tools (« Développement Desktop en C++ ») : voir app\README.md.
# Tout se fait dans dist\cache\qt-windows. À la fin, la fenêtre d'AstroCraft s'ouvre quelques secondes : c'est l'essai.
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path "$PSScriptRoot\..\..").Path
$work = Join-Path $root 'dist\cache\qt-windows'
$app = "$work\zip\AstroCraft"

function Invoke-Tool([string]$tool, [string[]]$with) {
    & $tool @with
    if ($LASTEXITCODE -ne 0) { throw "$tool $with : code $LASTEXITCODE" }
}

# Tout ce que ce script change dans l'environnement est remis à la fin
$saved = @{}
Get-ChildItem Env: | ForEach-Object { $saved[$_.Name] = $_.Value }
$encoding = [Console]::OutputEncoding
Push-Location $root
try {
    [Console]::OutputEncoding = New-Object Text.UTF8Encoding $false
    $dev = if ($env:ASTROCRAFT_DEV) { $env:ASTROCRAFT_DEV } else { "$env:USERPROFILE\.local\share\astrocraft-dev" }
    $qt = Get-ChildItem "$dev\qt\6.*\msvc*_64" -Directory -ErrorAction Ignore |
        Sort-Object { [version]$_.Parent.Name } | Select-Object -Last 1 -ExpandProperty FullName
    if (-not $qt) { throw "Qt est introuvable dans $dev\qt" }

    $where = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
    if (Test-Path $where) {
        $vs = & $where -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 `
            -property installationPath
    }
    if (-not $vs) { throw 'le compilateur C++ de Visual Studio est introuvable' }
    # Le compilateur se règle par un fichier .bat : on reprend les variables qu'il laisse
    & $env:ComSpec /c "`"$vs\VC\Auxiliary\Build\vcvars64.bat`" >nul && set" | ForEach-Object {
        $name, $value = $_ -split '=', 2
        if ($name) { [Environment]::SetEnvironmentVariable($name, $value) }
    }
    if (-not $env:VCToolsRedistDir) { throw "vcvars64.bat n'a pas marché" }

    # Un outil installé depuis l'ouverture du terminal n'est pas encore dans son PATH
    $cmake = "$vs\Common7\IDE\CommonExtensions\Microsoft\CMake"
    $env:Path = (@("$qt\bin", $env:Path, [Environment]::GetEnvironmentVariable('Path', 'User'),
                   [Environment]::GetEnvironmentVariable('Path', 'Machine'),
                   "$cmake\CMake\bin", "$cmake\Ninja") -ne $null) -join ';'
    foreach ($tool in 'cmake', 'ninja', 'cargo') {
        if (-not (Get-Command $tool -ErrorAction Ignore)) { throw "$tool est introuvable" }
    }
    $cmake = (Get-Command cmake).Source  # le PATH est réduit plus bas, pour l'essai

    $env:ASTROCRAFT_COMMIT = ''  # inconnu sans dépôt : code téléchargé en .zip
    if (Test-Path .git) { $env:ASTROCRAFT_COMMIT = git describe --always --dirty --abbrev=7 '--exclude=*' }

    New-Item -ItemType Directory -Force $work | Out-Null
    foreach ($name in 'install', 'zip', 'home') {  # restes d'une fabrication précédente
        if (Test-Path "$work\$name") { Remove-Item "$work\$name" -Recurse -Force }
    }
    Invoke-Tool cmake @('-S', 'app', '-B', "$work\build", '-G', 'Ninja', '-DCMAKE_BUILD_TYPE=Release',
                        "-DCMAKE_PREFIX_PATH=$qt", '-DASTROCRAFT_ENGINE=ON', '-DBUILD_TESTING=OFF')
    Invoke-Tool cmake @('--build', "$work\build")
    Invoke-Tool cmake @('--install', "$work\build", '--prefix', "$work\install") | Out-Null

    # Le programme et ses bibliothèques dans un seul dossier : rien à chercher dans « bin »
    New-Item -ItemType Directory -Force "$app\licences\qt", "$app\licences\rust" | Out-Null
    Copy-Item "$work\install\bin\*", "$work\install\plugins", "$work\install\qml" $app -Recurse
    [IO.File]::WriteAllText("$app\qt.conf", "[Paths]`nPrefix = .`n")
    # Outils de mise au point de Qt, et installateur des bibliothèques C++ : copiées à côté, elles suffisent.
    # Dessin : Windows a déjà Direct3D 11 et son compilateur. Le reste (OpenGL de secours, compilateur de Direct3D 12)
    # ne sert pas, et demanderait d'autres licences dans le zip.
    foreach ($name in 'vc_redist.x64.exe', 'plugins\qmltooling', 'opengl32sw.dll', 'd3dcompiler_47.dll', 'dxcompiler.dll',
                      'dxil.dll') {
        if (Test-Path "$app\$name") { Remove-Item "$app\$name" -Recurse -Force }
    }
    Copy-Item "$env:VCToolsRedistDir\x64\Microsoft.VC*.CRT\*.dll" $app
    # Une autre version de Qt pourrait en apporter de nouvelles, sans leur licence
    $unknown = Get-ChildItem "$app\*.dll" | Where-Object { $_.Name -notmatch '^(Qt6|msvcp140|vcruntime140|vccorlib140|concrt140)' }
    if ($unknown) { throw "bibliothèques sans licence dans le zip : $($unknown.Name)" }

    # Publié, le programme ne doit pas porter le nom de l'utilisateur : voir app\cmake\Engine.cmake
    $text = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes("$app\astrocraft.exe"))
    foreach ($path in "$env:USERPROFILE\", "$env:USERPROFILE/".Replace('\', '/')) {
        if ($text.IndexOf($path, [StringComparison]::OrdinalIgnoreCase) -ge 0) { throw 'chemins personnels dans astrocraft.exe' }
    }

    # Licences : AstroCraft, SEP, Qt (LGPL) et chaque bibliothèque Rust
    Copy-Item LICENSE "$app\licences\AstroCraft.txt"
    Copy-Item native\sep\LGPL_LICENSE.txt "$app\licences\SEP.txt"
    Copy-Item "$qt\sbom\qtbase*", "$qt\sbom\qtdeclarative*", "$qt\sbom\qtsvg*" "$app\licences\qt"
    $data = Invoke-Tool cargo @('metadata', '--format-version', '1', '--locked', '--manifest-path', 'rust\Cargo.toml',
                                '--filter-platform', 'x86_64-pc-windows-msvc')
    foreach ($package in ($data | ConvertFrom-Json).packages | Where-Object { $_.source }) {
        $to = "$app\licences\rust\$($package.name)-$($package.version)"
        New-Item -ItemType Directory $to | Out-Null
        [IO.File]::WriteAllText("$to\licence.txt", "$($package.license)`n$($package.repository)`n")
        Get-ChildItem (Split-Path $package.manifest_path) -File |
            Where-Object { $_.Name -match '^(LICEN|COPYING|NOTICE|UNLICENSE)' } | Copy-Item -Destination $to
    }

    # Un module oublié ne se voit qu'au lancement : on démarre vraiment, comme sur un ordinateur sans Qt, puis on quitte
    foreach ($name in 'QT_PLUGIN_PATH', 'QML_IMPORT_PATH', 'QML2_IMPORT_PATH') {
        [Environment]::SetEnvironmentVariable($name, $null)
    }
    $env:Path = "$env:SystemRoot\System32;$env:SystemRoot"
    $env:ASTROCRAFT_HOME = "$work\home"
    $env:QT_FORCE_STDERR_LOGGING = '1'
    $run = Start-Process "$app\astrocraft.exe" -PassThru -RedirectStandardError "$work\essai.log"
    $null = $run.Handle  # sans cela, PowerShell 5 oublie le code de sortie
    try {
        $limit = (Get-Date).AddSeconds(60)
        while (-not $run.HasExited -and $run.MainWindowHandle -eq 0) {
            if ((Get-Date) -gt $limit) { throw "la fenêtre ne s'ouvre pas" }
            Start-Sleep -Milliseconds 300
            $run.Refresh()
        }
        if (-not $run.HasExited) { Start-Sleep -Seconds 3; $run.Refresh() }  # l'accueil se charge après la fenêtre
        if ($run.HasExited) { throw "le programme s'est arrêté : code $($run.ExitCode). Voir $work\essai.log" }
        $foreign = $run.Modules | Where-Object { $_.ModuleName -match '^(Qt6|vcruntime|msvcp140)' -and
                                                 -not $_.FileName.StartsWith("$app\", 'OrdinalIgnoreCase') }
        if ($foreign) { throw "bibliothèques oubliées : $($foreign.ModuleName)" }
        $null = $run.CloseMainWindow()
        if (-not $run.WaitForExit(20000)) { throw 'le programme ne se ferme pas' }
        if ($run.ExitCode -ne 0) { throw "le programme finit avec le code $($run.ExitCode)" }
    } finally {
        if (-not $run.HasExited) { $run.Kill() }
    }
    $said = Get-Content "$work\essai.log" -Raw
    if ($said -match 'qrc:|QQmlApplicationEngine|module') { throw "avertissements au lancement :`n$said" }

    $version = [regex]::Match((Get-Content app\CMakeLists.txt -Raw), 'project\(AstroCraft VERSION ([0-9.]+)').Groups[1].Value
    $name = "AstroCraft-qt-$version-windows-x86_64.zip"
    if (Test-Path "$work\$name") { Remove-Item "$work\$name" }
    # Pas avec .NET : dans PowerShell 5, il sépare les dossiers du zip par « \ », que tous les logiciels ne comprennent pas
    Push-Location "$work\zip"
    try { Invoke-Tool $cmake @('-E', 'tar', 'cf', "$work\$name", '--format=zip', 'AstroCraft') } finally { Pop-Location }
    Move-Item "$work\$name" "$root\dist\$name" -Force  # remplacé d'un coup, à la fin
    Write-Host "dist\$name"
} finally {
    Pop-Location
    [Console]::OutputEncoding = $encoding
    Get-ChildItem Env: | Where-Object { -not $saved.ContainsKey($_.Name) } |
        ForEach-Object { [Environment]::SetEnvironmentVariable($_.Name, $null) }
    foreach ($name in $saved.Keys) { [Environment]::SetEnvironmentVariable($name, $saved[$name]) }
}
