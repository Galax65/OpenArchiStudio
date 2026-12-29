# Windows hosted runners have no physical GPU. Compare both rendering
# paths using the same Vulkan software rasterizer on every runner.
$ErrorActionPreference = 'Stop'
$dir = Join-Path $env:RUNNER_TEMP 'oas-vulkan'
New-Item -ItemType Directory -Force -Path $dir | Out-Null
$archive = Join-Path $dir 'mesa.7z'
$source = 'https://github.com/pal1000/mesa-dist-win/releases/download/26.3.3/mesa3d-26.3.3-release-msvc.7z'
Invoke-WebRequest -Uri $source -OutFile $archive -MaximumRetryCount 3
if ((Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash -ne '13e1eac06eae95235d9fc539479e76249aae620073db2a9f3724c25a4d92f48c') {
    throw 'Unexpected Mesa archive digest'
}
7z.exe e $archive "-o$dir" 'x64\vulkan_lvp.dll' 'x64\lvp_icd.x86_64.json' -y
if ($LASTEXITCODE) { exit $LASTEXITCODE }
# Use the official loader and its matching diagnostic tool. The runner
# image need not have Vulkan or a specific browser installed.
$runtime = Join-Path $dir 'vulkan-rt.zip'
Invoke-WebRequest -Uri 'https://sdk.lunarg.com/sdk/download/1.4.370.0/windows/vulkan-runtime-components.zip' -OutFile $runtime -MaximumRetryCount 3
if ((Get-FileHash -LiteralPath $runtime -Algorithm SHA256).Hash -ne 'c6da9e9a9cd77302e93fa4d1c5e1bbe7587abad80108d5dbebebe0d9ee9dd82f') {
    throw 'Unexpected Vulkan runtime digest'
}
7z.exe e $runtime "-o$dir" '*\x64\vulkan-1.dll' '*\x64\vulkaninfo.exe' -y
if ($LASTEXITCODE) { exit $LASTEXITCODE }
Add-Content -LiteralPath $env:GITHUB_PATH -Value $dir
$driver = (Resolve-Path -LiteralPath "$dir\lvp_icd.x86_64.json").Path
$env:VK_DRIVER_FILES = $driver
$env:VK_ICD_FILENAMES = $driver
# An elevated process may ignore the manifest environment variables.
# Register the same driver only on the disposable GitHub-hosted VM.
if ($env:GITHUB_ACTIONS -eq 'true' -and $env:RUNNER_ENVIRONMENT -eq 'github-hosted') {
    $key = [Microsoft.Win32.Registry]::LocalMachine.CreateSubKey('SOFTWARE\Khronos\Vulkan\Drivers')
    try { $key.SetValue($driver, 0, [Microsoft.Win32.RegistryValueKind]::DWord) }
    finally { $key.Close() }
}
$summary = & "$dir\vulkaninfo.exe" --summary
$summary | Write-Output
if ($LASTEXITCODE -or !($summary -match 'deviceName\s*=\s*llvmpipe')) {
    throw 'Vulkan did not enumerate the Mesa software device'
}
Add-Content -LiteralPath $env:GITHUB_ENV -Value @(
    'WGPU_BACKEND=vulkan'
    "VK_DRIVER_FILES=$driver"
    "VK_ICD_FILENAMES=$driver"
    'LP_NATIVE_VECTOR_WIDTH=128'
    'LP_NUM_THREADS=3'
    'OAS_REQUIRE_TEST_GPU=1'
)
