# Fabrique dist\AstroCraft-VERSION-windows-x86_64.zip. Il faut uv, Rust et le compilateur C++ de
# Visual Studio Build Tools (« Développement Desktop en C++ »).
#
#   powershell -ExecutionPolicy Bypass -File packaging\windows\build.ps1
#
# Tout se fait dans dist\cache\windows : ni .venv ni les projets de l'utilisateur ne sont touchés.
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path "$PSScriptRoot\..\..").Path
$work = Join-Path $root 'dist\cache\windows'
$python = Join-Path $work 'venv\Scripts\python.exe'

function Invoke-Tool([string]$tool, [string[]]$with) {
    & $tool @with
    if ($LASTEXITCODE -ne 0) { throw "$tool $with : code $LASTEXITCODE" }
}

# Un outil installé depuis l'ouverture du terminal n'est pas encore dans son PATH
$saved = @{}
foreach ($name in 'Path', 'UV_PROJECT_ENVIRONMENT', 'UV_PYTHON_PREFERENCE', 'ASTROCRAFT_HOME') {
    $saved[$name] = [Environment]::GetEnvironmentVariable($name)
}
Push-Location $root
try {
    $env:Path = (@($env:Path, [Environment]::GetEnvironmentVariable('Path', 'User'),
                   [Environment]::GetEnvironmentVariable('Path', 'Machine')) -ne $null) -join ';'
    foreach ($tool in 'uv', 'cargo') {
        if (-not (Get-Command $tool -ErrorAction Ignore)) { throw "$tool est introuvable" }
    }
    $env:UV_PROJECT_ENVIRONMENT = Join-Path $work 'venv'
    $env:UV_PYTHON_PREFERENCE = 'only-managed'

    New-Item -ItemType Directory -Force $work | Out-Null
    foreach ($name in 'wheels', 'app', 'build', 'home', 'zip') {  # restes d'une fabrication précédente
        $old = Join-Path $work $name
        if (Test-Path $old) { Remove-Item $old -Recurse -Force }
    }

    Invoke-Tool uv @('python', 'install', '--quiet', '3.12')
    # --reinstall-package : sans lui, uv garderait l'AstroCraft de la fois précédente
    Invoke-Tool uv @('sync', '--quiet', '--frozen', '--no-dev', '--no-editable', '--python', '3.12',
                     '--reinstall-package', 'astrocraft')
    Invoke-Tool uvx @('--quiet', 'maturin==1.16.0', 'build', '--release', '--locked',
                      '-m', 'native\Cargo.toml', '-i', $python, '-o', "$work\wheels")
    $wheel = (Get-ChildItem "$work\wheels\*.whl").FullName
    Invoke-Tool uv @('pip', 'install', '--quiet', '--python', $python, '--reinstall', $wheel)

    # Le programme se vérifie avant d'être emballé : sans moteur Rust, il serait beaucoup plus lent
    $version = & $python -m astrocraft --version
    Write-Host $version
    if ($version -notlike '*(Rust)') { throw 'moteur Rust absent' }
    $app = "$work\app\astrocraft"
    Invoke-Tool $python @('packaging\licenses.py', "$work\build\licences")
    Invoke-Tool uv @('pip', 'install', '--quiet', '--python', $python, 'pyinstaller==6.22.3')
    Invoke-Tool $python @('-m', 'PyInstaller', '--noconfirm', '--log-level', 'WARN',
                          '--distpath', "$work\app", '--workpath', "$work\build",
                          'packaging\astrocraft.spec')
    Move-Item "$work\build\licences" "$app\licences"

    # Un module oublié ne se voit qu'au lancement : on démarre vraiment, puis on quitte
    $free = New-Object Net.Sockets.TcpListener ([Net.IPAddress]::Loopback), 0
    $free.Start(); $port = $free.LocalEndpoint.Port; $free.Stop()
    $env:ASTROCRAFT_HOME = "$work\home"
    $run = Start-Process "$app\astrocraft.exe" @('--port', $port, '--no-browser') -PassThru
    $null = $run.Handle  # sans cela, PowerShell 5 oublie le code de sortie
    try {
        $info = $null
        $limit = (Get-Date).AddSeconds(60)
        while (-not $info) {
            if ($run.HasExited) { throw "l'exécutable s'est arrêté : code $($run.ExitCode)" }
            if ((Get-Date) -gt $limit) { throw "l'exécutable ne répond pas" }
            try { $info = Invoke-RestMethod "http://127.0.0.1:$port/api/info" -TimeoutSec 5 }
            catch { Start-Sleep -Milliseconds 300 }
        }
        if ($info.home -ne $env:ASTROCRAFT_HOME) { throw "un autre programme a répondu : $($info.home)" }
        $null = Invoke-RestMethod "http://127.0.0.1:$port/api/quit" -Method Post -Body '{}' `
            -ContentType 'application/json' -TimeoutSec 5
        if (-not $run.WaitForExit(20000)) { throw "l'exécutable ne se ferme pas" }
        if ($run.ExitCode -ne 0) { throw "l'exécutable finit avec le code $($run.ExitCode)" }
    } finally {
        if (-not $run.HasExited) { $run.Kill() }
    }

    $name = "AstroCraft-$($version.Split(' ')[1])-windows-x86_64"
    New-Item -ItemType Directory "$work\zip" | Out-Null
    Move-Item $app "$work\zip\AstroCraft"
    Invoke-Tool $python @('-c', 'import shutil, sys; shutil.make_archive(*sys.argv[1:])',
                          "$work\build\$name", 'zip', "$work\zip", 'AstroCraft')
    # Remplacé d'un coup, à la fin
    Move-Item "$work\build\$name.zip" "$root\dist\$name.zip" -Force
    Write-Host "dist\$name.zip"
} finally {
    Pop-Location
    foreach ($name in $saved.Keys) { [Environment]::SetEnvironmentVariable($name, $saved[$name]) }
}
