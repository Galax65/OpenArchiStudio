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
# On images without a system Vulkan loader, Chrome ships an x64 loader.
if (!(Test-Path -LiteralPath "$env:SystemRoot\System32\vulkan-1.dll")) {
    $loader = Get-ChildItem "$env:ProgramFiles\Google\Chrome\Application\*\vulkan-1.dll" |
        Sort-Object LastWriteTime -Descending | Select-Object -First 1
    if (!$loader) { throw 'No x64 Vulkan loader on this Windows runner' }
    Copy-Item -LiteralPath $loader.FullName -Destination $dir
    Add-Content -LiteralPath $env:GITHUB_PATH -Value $dir
}
$driver = (Resolve-Path -LiteralPath "$dir\lvp_icd.x86_64.json").Path
Add-Content -LiteralPath $env:GITHUB_ENV -Value @(
    'WGPU_BACKEND=vulkan'
    "VK_DRIVER_FILES=$driver"
    "VK_ICD_FILENAMES=$driver"
    'LP_NATIVE_VECTOR_WIDTH=128'
    'LP_NUM_THREADS=3'
    'OAS_REQUIRE_TEST_GPU=1'
)
