# Run in Developer PowerShell for VS 2022 with the Windows C++ workload.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$out = Join-Path $root 'target\native\winui'
New-Item -ItemType Directory -Force -Path $out | Out-Null
$nuget = (Get-Command nuget.exe -ErrorAction Stop).Source
$msbuild = (Get-Command msbuild.exe -ErrorAction Stop).Source
& $nuget restore "$root\Windows\packages.config" -PackagesDirectory "$out\packages" -NonInteractive -Source 'https://api.nuget.org/v3/index.json'
if ($LASTEXITCODE) { throw 'NuGet restore failed' }

$archive = "$out\libsodium-1.0.22-msvc.zip"
if (!(Test-Path $archive)) {
    Invoke-WebRequest -UseBasicParsing -Uri 'https://github.com/jedisct1/libsodium/releases/download/1.0.22-RELEASE/libsodium-1.0.22-msvc.zip' -OutFile $archive
}
if ((Get-FileHash $archive -Algorithm SHA256).Hash -ne '3e03a726fac4bc09cb61d8f29d658ef7a5eca0811de59082130414f7ca2e4279') {
    throw 'Unexpected libsodium archive digest'
}
Expand-Archive -LiteralPath $archive -DestinationPath $out -Force
& $msbuild "$root\Windows\ClipBridge.vcxproj" /m /p:Configuration=Release /p:Platform=x64 /t:Build
if ($LASTEXITCODE -or !(Test-Path "$out\app\ClipBridge.exe")) { throw 'WinUI build failed' }
Copy-Item "$root\LICENSE","$root\Windows\libsodium-LICENSE.txt" "$out\app"
Compress-Archive -Path "$out\app\*" -DestinationPath "$out\ClipBridge-winui-x64.zip" -Force
Write-Output "$out\ClipBridge-winui-x64.zip"
