# Construit Libris pour Windows 10/11 64 bits :
#   build\Libris-<version>-Windows-x64-Setup.exe     (Inno Setup, installation par utilisateur)
#   build\Libris-<version>-Windows-x64-portable.zip  (sans installation)
# Prérequis : Rust (cible x86_64-pc-windows-msvc), Node.js 20+ avec npm, Inno Setup 6 (ISCC.exe).
#   powershell -ExecutionPolicy Bypass -File distribution\build-windows.ps1
$ErrorActionPreference = 'Stop'
$Racine = Split-Path -Parent $PSScriptRoot
Set-Location $Racine

$Version = (Get-Content VERSION -Raw).Trim()
$CargoVersion = ((Select-String -Path Cargo.toml -Pattern '^version = "(.*)"' | Select-Object -First 1).Matches[0].Groups[1].Value)
if ($Version -ne $CargoVersion) { throw "VERSION ($Version) et Cargo.toml ($CargoVersion) diffèrent." }

$B = Join-Path $Racine 'build'
$App = Join-Path $B 'Libris'
if (Test-Path $App) { Remove-Item $App -Recurse -Force }
New-Item -ItemType Directory -Path $App -Force | Out-Null

# 1. Binaire. Les chemins de la machine de construction sont masqués (aucun nom d'utilisateur dans l'exe).
$CargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
$env:RUSTFLAGS = "--remap-path-prefix=$($env:USERPROFILE)=/home --remap-path-prefix=$CargoHome=/cargo --remap-path-prefix=$Racine=/libris $($env:RUSTFLAGS)"
cargo build --release --locked --target x86_64-pc-windows-msvc
if ($LASTEXITCODE) { throw 'cargo build a échoué' }
$Exe = Join-Path $Racine 'target\x86_64-pc-windows-msvc\release\libris.exe'

$octets = [IO.File]::ReadAllBytes($Exe)
if ([Text.Encoding]::Latin1.GetString($octets) -match '(?i)[A-Z]:\\Users\\') { throw "libris.exe contient encore un chemin C:\Users\ : construction refusée." }
$pe = [BitConverter]::ToInt32($octets, 0x3C)
if ([BitConverter]::ToUInt16($octets, $pe + 24 + 68) -ne 2) { throw 'libris.exe ouvrirait une console (sous-système différent de WINDOWS).' }

# 2. Feuille de style (versionnée, mais régénérée pour être sûr qu'elle est à jour).
npm ci --no-audit --no-fund
if ($LASTEXITCODE) { throw 'npm ci a échoué' }
npm run build:css
if ($LASTEXITCODE) { throw 'build:css a échoué' }

# 3. Dossier de l'application : libris.exe, ui\, lnreader\ (moteur sans Node.js : les light novels en ligne
#    sont indisponibles sous Windows, voir docs\INSTALLATION.md).
Copy-Item $Exe "$App\libris.exe"
Copy-Item ui "$App\ui" -Recurse
New-Item -ItemType Directory "$App\docs" | Out-Null
foreach ($d in 'GUIDE', 'INSTALLATION', 'DEPANNAGE') { Copy-Item "docs\$d.md" "$App\docs\$d.md" }  # centre d'aide
Copy-Item LICENSE "$App\LICENSE"
Copy-Item THIRD_PARTY_NOTICES.md "$App\THIRD_PARTY_NOTICES.md"
$LN = "$App\lnreader"
New-Item -ItemType Directory -Path $LN | Out-Null
foreach ($f in 'engine.js', 'package.json', 'package-lock.json', 'LICENSE-LNREADER') { Copy-Item "tools\lnreader\$f" $LN }
Copy-Item tools\lnreader\certs "$LN\certs" -Recurse
Push-Location $LN
npm ci --omit=dev --ignore-scripts --no-audit --no-fund
$code = $LASTEXITCODE
Pop-Location
if ($code) { throw 'npm ci (moteur) a échoué' }

# 4. Installateur Inno Setup.
$Iscc = (Get-Command iscc.exe -ErrorAction SilentlyContinue).Source
if (-not $Iscc) { $Iscc = "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe" }
if (-not (Test-Path $Iscc)) { throw 'Inno Setup 6 introuvable (choco install innosetup).' }
& $Iscc "/DVersion=$Version" "/DSource=$App" "/O$B" distribution\libris.iss
if ($LASTEXITCODE) { throw 'Inno Setup a échoué' }

# 5. Version portable : le même programme, sans installation.
Copy-Item distribution\LISEZMOI-portable.txt "$App\LISEZMOI.txt"
$Zip = "$B\Libris-$Version-Windows-x64-portable.zip"
if (Test-Path $Zip) { Remove-Item $Zip }
Compress-Archive -Path $App -DestinationPath $Zip -CompressionLevel Optimal
Remove-Item "$App\LISEZMOI.txt"

Get-ChildItem $B -Filter "Libris-$Version-*" | ForEach-Object { '{0} ({1:N1} Mo)' -f $_.Name, ($_.Length / 1MB) }
