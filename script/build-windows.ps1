# Run in Developer PowerShell with the Windows C++ workload.
param([switch]$Windows10)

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
$variant = if ($Windows10) { 'win10' } else { 'single' }
$bin = "$out\$variant-build"
$publish = "$out\$variant"
$zip = if ($Windows10) { "$out\ClipBridge-winui-win10-x64.zip" } else { "$out\ClipBridge-winui-x64.zip" }
& $msbuild "$root\Windows\ClipBridge.vcxproj" /m /p:Configuration=Release /p:Platform=x64 /t:Build `
    "/p:OutDir=$bin\\" "/p:WindowsAppSdkBootstrapInitialize=$($Windows10.IsPresent)"
if ($LASTEXITCODE -or !(Test-Path "$bin\ClipBridge.exe")) { throw 'WinUI build failed' }

# Keep SDK copy-local files and debug symbols out of the release.
$files = @('ClipBridge.exe')
if ($Windows10) { $files += 'Microsoft.WindowsAppRuntime.Bootstrap.dll' }
New-Item -ItemType Directory -Force -Path $publish | Out-Null
foreach ($file in $files) { Copy-Item -LiteralPath "$bin\$file" -Destination $publish -Force }
Compress-Archive -LiteralPath ($files | ForEach-Object { "$publish\$_" }) -DestinationPath $zip -Force
Write-Output "$publish\ClipBridge.exe"
Write-Output $zip
